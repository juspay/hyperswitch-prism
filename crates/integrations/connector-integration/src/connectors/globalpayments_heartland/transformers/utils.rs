use super::*;

/// Serialises one PosGateway request into the verified SOAP 1.1 envelope.
///
/// Portico takes **plain nested XML** — unlike `bamboraapac`, there is no `<![CDATA[…]]>`
/// wrapper, and adding one produces a body the gateway rejects. Both the header and the
/// transaction element go through `quick_xml::se` so every value is XML-escaped; only the
/// fixed envelope scaffolding is formatted in.
pub(super) fn to_pos_request_envelope<TXN: Serialize>(
    header: &GlobalpaymentsHeartlandRequestHeader,
    transaction: &TXN,
) -> String {
    // A serialization failure must never produce a SENDABLE request. The previous fallbacks
    // (`<Header/>` and an empty transaction) are both well-formed XML, so
    // `validate_xml_structure` passed them and the connector posted a request carrying no
    // `SecretAPIKey` — Portico then rejected it as an auth failure, with nothing anywhere
    // pointing at the real cause.
    //
    // `GetSoapXml::to_soap_xml` returns `String`, not `Result`, and is shared with other
    // connectors, so the error cannot be returned from here. Instead the fallback is
    // deliberately malformed: `validate_xml_structure` rejects it and the request is never
    // sent, and the failure is logged rather than swallowed.
    let header_xml = quick_xml::se::to_string(header).unwrap_or_else(|error| {
        tracing::error!(
            ?error,
            "globalpayments_heartland: failed to serialize request header"
        );
        String::from("<SerializationFailed")
    });
    let transaction_xml = quick_xml::se::to_string(transaction).unwrap_or_else(|error| {
        tracing::error!(
            ?error,
            "globalpayments_heartland: failed to serialize transaction"
        );
        String::from("<SerializationFailed")
    });

    format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">"#,
            r#"<soap:Body>"#,
            r#"<PosRequest xmlns="http://Hps.Exchange.PosGateway">"#,
            r#"<Ver1.0>{}<Transaction>{}</Transaction></Ver1.0>"#,
            r#"</PosRequest></soap:Body></soap:Envelope>"#
        ),
        header_xml, transaction_xml
    )
}

pub(super) fn payment_error_response(
    header: &GlobalpaymentsHeartlandResponseHeader,
    code: String,
    message: String,
    http_code: u16,
    status: AttemptStatus,
) -> ErrorResponse {
    ErrorResponse {
        status_code: http_code,
        code,
        message: message.clone(),
        reason: Some(message),
        attempt_status: Some(FlowStatus::Payment(status)),
        connector_transaction_id: header.gateway_txn_id.clone(),
        network_decline_code: None,
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}

/// `status` is what the refund should be left as. A genuine rejection passes
/// `RefundStatus::Failure`; a failed sync QUERY passes the status it started with.
///
/// `generate_refund_sync_response` has no 2xx fallback — it reads `attempt_status` and
/// `unwrap_or_default()`s — so omitting it does not hold the status, it erases it.
pub(super) fn refund_error_response(
    header: &GlobalpaymentsHeartlandResponseHeader,
    http_code: u16,
    status: RefundStatus,
) -> ErrorResponse {
    let message = header.error_message();
    ErrorResponse {
        status_code: http_code,
        code: header.error_code(),
        message: message.clone(),
        reason: Some(message),
        attempt_status: Some(FlowStatus::Refund(status)),
        connector_transaction_id: header.gateway_txn_id.clone(),
        network_decline_code: None,
        network_advice_code: None,
        network_error_message: None,
        typed_connector_response: None,
        raw_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
    }
}
