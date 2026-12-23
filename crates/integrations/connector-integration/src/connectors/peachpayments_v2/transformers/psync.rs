use super::*;

impl TryFrom<ResponseRouterData<PeachpaymentsV2PaymentsResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<PeachpaymentsV2PaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = item.response;
        let router_data = item.router_data;
        let http_code = item.http_code;

        // PSync is authoritative for the current payment. Build every integrity
        // value from this response rather than carrying forward Authorize data.
        let response_integrity_object = PaymentResponseIntegrityObject::from(&response);
        let payment_id =
            required_payment_response_id(&response_integrity_object.payment_id, http_code)?;
        let status = AttemptStatus::from(response.status);
        let framework_integrity = Some(PaymentSynIntegrityObject {
            amount: response_integrity_object.amount,
            currency: response_integrity_object.currency,
        });
        let connector_metadata = serde_json::to_value(&response_integrity_object).change_context(
            crate::utils::response_handling_fail(
                http_code,
                "peachpayments_v2: failed to serialize PSync payment integrity metadata",
            ),
        )?;

        if response.status == PeachpaymentsV2IntentStatus::Failed {
            return Ok(Self {
                resource_common_data: PaymentFlowData {
                    status,
                    connector_feature_data: Some(Secret::new(connector_metadata)),
                    ..router_data.resource_common_data.clone()
                },
                request: PaymentsSyncData {
                    integrity_object: framework_integrity,
                    ..router_data.request.clone()
                },
                response: Err(in_band_failure(&response, http_code, payment_id)),
                ..router_data
            });
        }

        let redirection_data = redirection_data(&response, http_code)?;
        // Both public reference fields alias this value in the shared converter, so
        // retain Peach's provider reference separately in integrity/feature metadata.
        let reference_id = Some(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        );

        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_feature_data: Some(Secret::new(connector_metadata.clone())),
                ..router_data.resource_common_data.clone()
            },
            request: PaymentsSyncData {
                integrity_object: framework_integrity,
                ..router_data.request.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(payment_id),
                redirection_data,
                connector_metadata: Some(connector_metadata),
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: reference_id,
                incremental_authorization_allowed: None,
                splits: None,
                status_code: http_code,
                payment_account_reference: None,
            }),
            ..router_data
        })
    }
}
