use super::*;

// =============================================================================
// RSYNC — QueryTrade/V2 (see `credit_detail`)
// =============================================================================

pub type EcpayRefundSyncRequest = EcpaySigned<EcpayCreditDetailParams>;
pub type EcpayRefundSyncResponse = EcpayCreditDetailResponse;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcpayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    > for EcpayRefundSyncRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcpayRouterData<
            RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        // Read from the connector refund id Refund built, never reconstructed.
        let gwsr = EcpayConnectorRefundId::gwsr(&router_data.request.connector_refund_id)
            .ok_or_else(|| {
                report!(IntegrationError::InvalidDataFormat {
                    field_name: "connector_refund_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "ecpay: expected `{gwsr}-{refund_id}` as built by the Refund flow"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;
        let refund_money = router_data.request.refund_money.as_ref().ok_or_else(|| {
            report!(IntegrationError::MissingRequiredField {
                field_name: "refund_amount",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "ecpay: QueryTrade/V2 requires CreditAmount".to_string(),
                    ),
                    doc_url: Some(CREDIT_DETAIL_DOC_URL.to_string()),
                    ..Default::default()
                },
            })
        })?;

        credit_detail_request(
            &router_data.connector_config,
            gwsr,
            EcpayAmount::from_money(refund_money)?,
        )
    }
}

impl EcpayCloseRecord {
    /// Whether this refund record can include a refund of `refunded`. A record holds one or
    /// more whole refunds, so it is never smaller than a refund it includes. An unreadable
    /// amount rules nothing out.
    fn can_include(&self, refunded: EcpayAmount) -> bool {
        EcpayAmount::from_wire(&self.amount)
            .is_none_or(|amount| amount.whole_twd().abs() >= refunded.whole_twd())
    }
}

/// The status of a refund of `refunded`, read from the order's refund records.
///
/// ECPay returns no refund id, and adds a refund to the order's refund record that is still
/// queued, if there is one (seen on stage). So a record cannot be matched to one
/// refund: the status is read from every record large enough to include it. Anything not
/// provably final stays pending; in particular, a settled refund reads
/// pending while a later refund of the same or a larger amount is queued.
pub fn refund_status_from_records(
    records: &[EcpayCloseRecord],
    refunded: Option<EcpayAmount>,
) -> RefundStatus {
    let refunds: Vec<&EcpayCloseRecord> = records
        .iter()
        .filter(|record| {
            record.is_refund() && refunded.is_none_or(|refunded| record.can_include(refunded))
        })
        .collect();
    let all = |wanted: &[EcpayCreditStatus]| {
        !refunds.is_empty() && refunds.iter().all(|record| wanted.contains(&record.status))
    };
    if all(&[EcpayCreditStatus::Closed]) {
        RefundStatus::Success
    } else if all(&[
        EcpayCreditStatus::Cancelled,
        EcpayCreditStatus::OperationCancelled,
    ]) {
        RefundStatus::Failure
    } else {
        // No record of this refund yet, one still queued, an unknown state, or settled and
        // cancelled records that could both include it.
        RefundStatus::Pending
    }
}

impl TryFrom<ResponseRouterData<EcpayRefundSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcpayRefundSyncResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let ResponseRouterData {
            response,
            router_data,
            http_code,
        } = item;
        let connector_refund_id = router_data.request.connector_refund_id.clone();

        let refund_status = response
            .detail_of(
                EcpayConnectorRefundId::gwsr(&connector_refund_id),
                http_code,
            )?
            .map(|detail| {
                refund_status_from_records(
                    detail.close_data.as_deref().unwrap_or_default(),
                    // The request could only be built from a valid amount.
                    router_data
                        .request
                        .refund_money
                        .as_ref()
                        .and_then(|money| EcpayAmount::from_money(money).ok()),
                )
            });

        let response_data = match refund_status {
            Some(RefundStatus::Failure) => Err(in_band_error(
                None,
                Some("The ECPay refund record was cancelled"),
                None,
                http_code,
                Some(FlowStatus::Refund(RefundStatus::Failure)),
                Some(router_data.request.connector_transaction_id.clone()),
            )),
            Some(status) => Ok(RefundsResponseData {
                connector_refund_id: connector_refund_id.clone(),
                refund_status: status,
                status_code: http_code,
                acquirer_reference_number: None,
            }),
            None => Err(in_band_error(
                None,
                Some(&response.rtn_msg),
                None,
                http_code,
                None,
                Some(router_data.request.connector_transaction_id.clone()),
            )),
        };

        // QueryTrade/V2 is keyed by gwsr, not by the refund: mirror the request's ids.
        let integrity_object = Some(RefundSyncIntegrityObject {
            connector_transaction_id: router_data.request.connector_transaction_id.clone(),
            connector_refund_id,
        });

        Ok(Self {
            response: response_data,
            resource_common_data: RefundFlowData {
                // A failed query keeps the refund's current status.
                status: refund_status.unwrap_or(router_data.resource_common_data.status),
                ..router_data.resource_common_data
            },
            request: RefundSyncData {
                integrity_object,
                ..router_data.request
            },
            ..router_data
        })
    }
}
