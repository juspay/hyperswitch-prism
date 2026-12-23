use super::*;

// =============================================================================
// RSYNC — POST /CreditDetail/QueryTrade/V2 (https://developers.ecpay.com.tw/?p=2894)
// =============================================================================

#[derive(Debug, Serialize)]
pub struct EcpayCreditDetailParams {
    #[serde(rename = "MerchantID")]
    merchant_id: Secret<String>,
    /// The card authorization serial `gwsr`.
    #[serde(rename = "CreditRefundId")]
    credit_refund_id: String,
    /// Required, but ECPay answers identically whatever it is (100, 50 and 999 for a 100
    /// order, seen on stage); the refund amount is sent.
    #[serde(rename = "CreditAmount")]
    credit_amount: EcpayAmount,
    #[serde(rename = "CreditCheckCode")]
    credit_check_code: Secret<String>,
}

pub type EcpayRefundSyncRequest = EcpaySigned<EcpayCreditDetailParams>;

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
        let auth = EcpayAuthType::try_from(&router_data.connector_config)?;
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

        Self::sign(
            EcpayCreditDetailParams {
                merchant_id: auth.merchant_id.clone(),
                credit_refund_id: gwsr.to_string(),
                credit_amount: EcpayAmount::from_money(refund_money)?,
                credit_check_code: auth.credit_check_code.clone(),
            },
            &auth.signing_keys,
        )
    }
}

/// The QueryTrade/V2 answer (JSON, unsigned).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcpayRefundSyncResponse {
    /// Empty on success; otherwise why the query failed (`error_nopay`, a wrong CreditCheckCode, …).
    #[serde(rename = "RtnMsg", default)]
    pub rtn_msg: String,
    #[serde(rename = "RtnValue")]
    pub rtn_value: Option<EcpayCreditDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcpayCreditDetail {
    /// The `gwsr` queried. The doc example shows leading zeros (`0015625112`).
    #[serde(rename = "TradeID")]
    pub trade_id: String,
    /// One record per capture (positive `amount`) or refund (negative `amount`).
    #[serde(default)]
    pub close_data: Option<Vec<EcpayCloseRecord>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcpayCloseRecord {
    pub sno: String,
    pub status: EcpayCloseStatus,
    /// Signed whole TWD, as a string: `"-50"` for a refund.
    pub amount: String,
}

/// `close_data.status` (https://developers.ecpay.com.tw/?p=2894; the English page lists
/// English labels, but ECPay answers in Chinese).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EcpayCloseStatus {
    /// To be closed: queued for ECPay's nightly batch.
    #[serde(rename = "要關帳")]
    ToBeClosed,
    /// Closed: sent to the bank.
    #[serde(rename = "已關帳")]
    Closed,
    /// Cancelled.
    #[serde(rename = "已取消")]
    Cancelled,
    /// Operation cancelled: undone with `E` (seen on stage).
    #[serde(rename = "操作取消")]
    OperationCancelled,
    /// ECPay lists more states in English; an unclassified one must not fail the answer.
    #[serde(other)]
    Unknown,
}

impl EcpayCloseRecord {
    fn is_refund(&self) -> bool {
        self.amount.trim_start().starts_with('-')
    }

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
    let all = |wanted: &[EcpayCloseStatus]| {
        !refunds.is_empty() && refunds.iter().all(|record| wanted.contains(&record.status))
    };
    if all(&[EcpayCloseStatus::Closed]) {
        RefundStatus::Success
    } else if all(&[
        EcpayCloseStatus::Cancelled,
        EcpayCloseStatus::OperationCancelled,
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

        let refund_status = match (response.rtn_msg.is_empty(), &response.rtn_value) {
            (true, Some(detail)) => {
                // The answer must be about the authorization that was queried.
                let queried = EcpayConnectorRefundId::gwsr(&connector_refund_id);
                if queried.map(trim_leading_zeros) != Some(trim_leading_zeros(&detail.trade_id)) {
                    return Err(report!(handling_failed(
                        Some(http_code),
                        "ecpay: QueryTrade/V2 answered for a different gwsr",
                    )));
                }
                Some(refund_status_from_records(
                    // `close_data` is null while nothing has been captured or refunded (seen
                    // on stage): no records.
                    detail.close_data.as_deref().unwrap_or_default(),
                    // The request could only be built from a valid amount.
                    router_data
                        .request
                        .refund_money
                        .as_ref()
                        .and_then(|money| EcpayAmount::from_money(money).ok()),
                ))
            }
            // A failed query proves nothing about the refund.
            (true, None) | (false, _) => None,
        };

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

fn trim_leading_zeros(id: &str) -> &str {
    id.trim_start_matches('0')
}
