#![allow(clippy::expect_used)]

use common_enums::{AttemptStatus, RefundStatus};
use common_utils::metadata::MaskedMetadata;
use domain_types::{
    connector_flow::{PSync, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsResponseData, PaymentsSyncData, ResponseId,
        SettlementStatus,
    },
    payment_method_data::DefaultPCIHolder,
    router_data::{ConnectorSpecificConfig, FlowStatus},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::Connectors,
    utils::ForeignTryFrom,
};
use grpc_api_types::payments::PaymentServiceVoidRequest;
use hyperswitch_masking::Secret;
use interfaces::{api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2};

use super::Flywire;

fn void_data() -> RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData> {
    let request = PaymentServiceVoidRequest {
        connector_transaction_id: "ABC123456789".to_owned(),
        ..Default::default()
    };
    let mut connectors = Connectors::default();
    connectors.flywire.base_url = "https://example.com".to_owned();
    RouterDataV2 {
        flow: Default::default(),
        resource_common_data: PaymentFlowData::foreign_try_from((
            request.clone(),
            connectors,
            &MaskedMetadata::default(),
        ))
        .expect("valid payment flow"),
        connector_config: ConnectorSpecificConfig::Flywire {
            api_key: Secret::new("test-key".to_owned()),
            recipient_id: "ABC".to_owned(),
            shared_secret: None,
            base_url: None,
        },
        request: PaymentVoidData::foreign_try_from(request).expect("valid void request"),
        response: Err(Default::default()),
    }
}

#[test]
fn void_uses_payment_id_and_requires_no_body() {
    let connector = Flywire::<DefaultPCIHolder>::new();
    let mut data = void_data();
    assert_eq!(
        connector.get_url(&data).expect("cancel URL"),
        "https://example.com/payments/v1/payments/ABC123456789/cancel"
    );
    assert!(connector
        .get_request_body(&data)
        .expect("request body")
        .is_none());
    data.request.connector_transaction_id.clear();
    assert!(connector.get_url(&data).is_err());
}

#[test]
fn only_no_content_confirms_cancellation() {
    let connector = Flywire::<DefaultPCIHolder>::new();
    let data = void_data();
    let handle = |status_code| {
        connector.handle_response_v2(
            &data,
            None,
            Response {
                headers: None,
                response: Default::default(),
                status_code,
            },
        )
    };
    let result = handle(204).expect("empty 204");
    assert_eq!(result.resource_common_data.status, AttemptStatus::Voided);
    assert!(matches!(
        result.response,
        Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(id),
            status_code: 204,
            ..
        }) if id == data.request.connector_transaction_id
    ));
    assert!(handle(200).is_err());
}

#[test]
fn invalid_status_distinguishes_cancel_and_refund_errors() {
    let connector = Flywire::<DefaultPCIHolder>::new();
    let config = void_data().connector_config;
    let detail = serde_json::json!({
        "message": "Cancellation not allowed for current payment status",
        "type": "invalid_status",
        "param": "status"
    });
    let response = |errors: serde_json::Value| Response {
        headers: None,
        status_code: 422,
        response: serde_json::json!({
            "title": "Unprocessable Entity",
            "status": 422,
            "detail": "Validation Error",
            "errors": errors,
        })
        .to_string()
        .into(),
    };
    let cancel = ConnectorIntegrationV2::<
        Void,
        PaymentFlowData,
        PaymentVoidData,
        PaymentsResponseData,
    >::get_error_response_v2(connector, response(detail), None, &config)
    .expect("single cancellation error");
    assert!(matches!(
        cancel.attempt_status,
        Some(FlowStatus::Payment(AttemptStatus::VoidFailed))
    ));
    assert_eq!(
        cancel.reason.as_deref(),
        Some("Cancellation not allowed for current payment status")
    );

    let refund = connector
        .build_error_response(
            response(serde_json::json!([{"type":"invalid_status"}])),
            None,
            &config,
        )
        .expect("refund error array");
    assert!(matches!(
        refund.attempt_status,
        Some(FlowStatus::Refund(RefundStatus::Failure))
    ));
}

#[test]
fn payment_sync_exposes_only_available_reversals() {
    let connector = Flywire::<DefaultPCIHolder>::new();
    let payment = void_data();
    let data = RouterDataV2::<PSync, _, _, PaymentsResponseData> {
        flow: Default::default(),
        resource_common_data: payment.resource_common_data,
        connector_config: payment.connector_config,
        request: PaymentsSyncData::default(),
        response: Err(Default::default()),
    };
    for (status, reason, attempt, settlement) in [
        (
            "initiated",
            None,
            AttemptStatus::Pending,
            Some(SettlementStatus::NotSettled),
        ),
        (
            "failed",
            None,
            AttemptStatus::Failure,
            Some(SettlementStatus::NotSettled),
        ),
        (
            "delivered",
            None,
            AttemptStatus::Charged,
            Some(SettlementStatus::Settled),
        ),
        ("processed", None, AttemptStatus::Pending, None),
        ("guaranteed", None, AttemptStatus::Charged, None),
        (
            "cancelled",
            Some("cancelled_by_user"),
            AttemptStatus::Voided,
            None,
        ),
        ("cancelled", Some("rejected"), AttemptStatus::Failure, None),
        (
            "cancelled",
            Some("duplicated"),
            AttemptStatus::Failure,
            None,
        ),
        ("cancelled", None, AttemptStatus::Failure, None),
        ("expired", None, AttemptStatus::Failure, None),
        ("unrecognized", None, AttemptStatus::Pending, None),
    ] {
        let response = Response {
            headers: None,
            response: serde_json::json!({
                "payment_id": "ABC123456789",
                "status": status,
                "cancellation_reason": reason,
            })
            .to_string()
            .into(),
            status_code: 200,
        };
        let result = connector
            .handle_response_v2(&data, None, response)
            .expect("payment sync");
        assert_eq!(result.resource_common_data.status, attempt, "{status}");
        assert_eq!(
            result.resource_common_data.settlement_status, settlement,
            "{status}"
        );
    }
}
