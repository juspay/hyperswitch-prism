#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::connectors::jpmorgan::{responses, transformers, Jpmorgan};
    use common_enums::{AttemptStatus, RefundStatus};
    use common_utils::errors::CustomResult;
    use domain_types::{
        connector_flow::{Authorize, Refund, ServerAuthenticationToken},
        connector_types::{
            PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, RefundFlowData,
            RefundsData, RefundsResponseData, ServerAuthenticationTokenRequestData,
            ServerAuthenticationTokenResponseData,
        },
        errors::ConnectorError,
        merchant_authentication_flow_data::MerchantAuthenticationFlowData,
        payment_method_data::DefaultPCIHolder,
        router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
        router_response_types::Response,
    };
    use interfaces::connector_integration_v2::ConnectorIntegrationV2;

    fn authorize_server_error(
        status_code: u16,
        body: &'static [u8],
    ) -> CustomResult<ErrorResponse, ConnectorError> {
        <Jpmorgan<DefaultPCIHolder> as ConnectorIntegrationV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<DefaultPCIHolder>,
            PaymentsResponseData,
        >>::get_5xx_error_response(
            Jpmorgan::new(),
            Response {
                status_code,
                response: body.into(),
                headers: None,
            },
            None,
            &ConnectorSpecificConfig::NoKey,
        )
    }

    #[test]
    fn structured_payment_server_error_uses_jpmorgan_details() {
        let error = authorize_server_error(
            503,
            br#"{
            "responseStatus":"ERROR",
            "responseCode":"PROCESSING_ERROR",
            "responseMessage":"Unable to process payment"
        }"#,
        )
        .unwrap();
        assert_eq!(error.status_code, 503);
        assert_eq!(
            error.get_attempt_status_for_grpc(error.status_code, AttemptStatus::Pending),
            Some(AttemptStatus::Failure)
        );
        assert_eq!(error.code, "PROCESSING_ERROR");
        assert_eq!(error.message, "Unable to process payment");
        assert!(error.typed_connector_response.is_some());
    }

    #[test]
    fn structured_token_server_error_uses_oauth_details() {
        let error = <Jpmorgan<DefaultPCIHolder> as ConnectorIntegrationV2<
            ServerAuthenticationToken,
            MerchantAuthenticationFlowData,
            ServerAuthenticationTokenRequestData,
            ServerAuthenticationTokenResponseData,
        >>::get_5xx_error_response(
            Jpmorgan::new(),
            Response {
                status_code: 503,
                response:
                    br#"{"error":"temporarily_unavailable","error_description":"Try again later"}"#
                        .as_slice()
                        .into(),
                headers: None,
            },
            None,
            &ConnectorSpecificConfig::NoKey,
        )
        .unwrap();
        assert_eq!(error.code, "temporarily_unavailable");
        assert_eq!(error.message, "Try again later");
    }

    #[test]
    fn unrecognized_server_error_returns_a_deserialization_error() {
        for body in [
            b"<html>Bad gateway</html>".as_slice(),
            br#"{"message":"proxy error"}"#,
            b"",
            &[0xff],
        ] {
            let error = authorize_server_error(502, body).unwrap_err();
            assert!(matches!(
                error.current_context(),
                ConnectorError::ResponseDeserializationFailed { .. }
            ));
            assert_eq!(error.current_context().http_status_code(), Some(502));
        }
    }

    #[test]
    fn refund_server_error_marks_the_refund_failed() {
        let error = <Jpmorgan<DefaultPCIHolder> as ConnectorIntegrationV2<
            Refund,
            RefundFlowData,
            RefundsData,
            RefundsResponseData,
        >>::get_5xx_error_response(
            Jpmorgan::new(),
            Response {
                status_code: 503,
                response: br#"{"responseStatus":"ERROR","responseCode":"REFUND_ERROR","responseMessage":"Refund unavailable"}"#.as_slice().into(),
                headers: None,
            },
            None,
            &ConnectorSpecificConfig::NoKey,
        )
        .unwrap();
        assert_eq!(
            error.attempt_status,
            Some(FlowStatus::Refund(RefundStatus::Failure))
        );
    }

    #[test]
    fn refund_status_code_is_the_http_status_not_the_textual_response_code() {
        let response: responses::JpmorganRefundResponse =
            serde_json::from_value(serde_json::json!({
                "transactionId": "TXN1",
                "requestId": "REQ1",
                "transactionState": "CLOSED",
                "responseStatus": "SUCCESS",
                "responseCode": "APPROVED",
                "responseMessage": "Approved"
            }))
            .unwrap();
        let data = transformers::refunds_response_data(&response, 201).unwrap();
        assert_eq!(data.status_code, 201);
    }

    #[test]
    fn validation_error_in_a_2xx_payment_response_is_exposed_in_detail() {
        let response: responses::JpmorganPaymentsResponse =
            serde_json::from_value(serde_json::json!({
                "transactionId": "TXN1",
                "requestId": "REQ1",
                "transactionState": "ERROR",
                "responseStatus": "ERROR",
                "responseCode": "VALIDATION_ERROR",
                "responseMessage": "Request contains validation error",
                "validationErrors": [{
                    "code": "INVALID_DATA",
                    "message": "Amount does not equal Line item totals",
                    "entity": "amount"
                }]
            }))
            .unwrap();

        assert_eq!(
            response.detailed_error_message().as_deref(),
            Some("Request contains validation error: Amount does not equal Line item totals")
        );
    }
}
