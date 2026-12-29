use super::*;

// =============================================================================
// CARD TRANSACTION DETAIL — POST /CreditDetail/QueryTrade/V2, used by PSync and RSync
// (https://developers.ecpay.com.tw/?p=2894)
// =============================================================================

#[derive(Debug, Serialize)]
pub struct EcpayCreditDetailParams {
    #[serde(rename = "MerchantID")]
    merchant_id: Secret<String>,
    /// The card authorization serial `gwsr`.
    #[serde(rename = "CreditRefundId")]
    credit_refund_id: String,
    /// Required, but ECPay answers identically whatever it is (100, 50 and 999 for a 100
    /// order, seen on stage).
    #[serde(rename = "CreditAmount")]
    credit_amount: EcpayAmount,
    #[serde(rename = "CreditCheckCode")]
    credit_check_code: Secret<String>,
}

pub(super) fn credit_detail_request(
    config: &ConnectorSpecificConfig,
    gwsr: &str,
    amount: EcpayAmount,
) -> Result<EcpaySigned<EcpayCreditDetailParams>, error_stack::Report<IntegrationError>> {
    let auth = EcpayAuthType::try_from(config)?;
    EcpaySigned::sign(
        EcpayCreditDetailParams {
            merchant_id: auth.merchant_id.clone(),
            credit_refund_id: gwsr.to_string(),
            credit_amount: amount,
            credit_check_code: auth.credit_check_code.clone(),
        },
        &auth.signing_keys,
    )
}

/// The QueryTrade/V2 answer (JSON, unsigned).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcpayCreditDetailResponse {
    /// Empty on success; otherwise why the query failed (`error_nopay`, a wrong CreditCheckCode, …).
    #[serde(rename = "RtnMsg", default)]
    pub rtn_msg: String,
    /// The docs say a failed query returns an "empty value"; stage answered null.
    #[serde(rename = "RtnValue", deserialize_with = "detail_or_empty")]
    pub rtn_value: Option<EcpayCreditDetail>,
}

/// Reads null and `""` as no detail. The key itself stays required: it is what tells this
/// answer from a QueryTradeInfo one in `EcpayPSyncResponse`.
fn detail_or_empty<'de, D>(deserializer: D) -> Result<Option<EcpayCreditDetail>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(text) if text.is_empty() => Ok(None),
        detail => serde_json::from_value(detail)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcpayCreditDetail {
    /// The `gwsr` queried. The doc example shows leading zeros (`0015625112`).
    #[serde(rename = "TradeID")]
    pub trade_id: String,
    /// The amount authorized, whole TWD, as a string.
    #[serde(default)]
    pub amount: String,
    /// The state of the authorization itself. Once there are close records it can follow the
    /// latest one, a refund included (seen on stage).
    pub status: Option<EcpayCreditStatus>,
    /// One record per capture (positive `amount`) or refund (negative `amount`); null while
    /// there is none (seen on stage).
    #[serde(default)]
    pub close_data: Option<Vec<EcpayCloseRecord>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcpayCloseRecord {
    pub sno: String,
    pub status: EcpayCreditStatus,
    /// Signed whole TWD, as a string: `"-50"` for a refund.
    pub amount: String,
}

/// `status` of an authorization and of its close records (https://developers.ecpay.com.tw/?p=2894;
/// the English page lists English labels, but ECPay answers in Chinese).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EcpayCreditStatus {
    /// Not authorized: the bank has not completed the authorization.
    #[serde(rename = "未授權")]
    NotAuthorized,
    /// Authorized.
    #[serde(rename = "已授權")]
    Authorized,
    /// To be closed: queued for ECPay's nightly batch.
    #[serde(rename = "要關帳")]
    ToBeClosed,
    /// Closed: sent to the bank.
    #[serde(rename = "已關帳")]
    Closed,
    /// Cancelled: the authorization was released with `N` (seen on stage).
    #[serde(rename = "已取消")]
    Cancelled,
    /// Operation cancelled: a close undone with `E` (seen on stage).
    #[serde(rename = "操作取消")]
    OperationCancelled,
    /// ECPay lists more states in English; an unclassified one must not fail the answer.
    #[serde(other)]
    Unknown,
}

impl EcpayCreditDetailResponse {
    /// The detail of the authorization `queried`, or `None` when the query failed: that
    /// proves nothing about the payment or its refunds.
    pub(super) fn detail_of(
        &self,
        queried: Option<&str>,
        http_code: u16,
    ) -> Result<Option<&EcpayCreditDetail>, error_stack::Report<ConnectorError>> {
        let Some(detail) = self.rtn_value.as_ref().filter(|_| self.rtn_msg.is_empty()) else {
            return Ok(None);
        };
        if queried.map(trim_leading_zeros) != Some(trim_leading_zeros(&detail.trade_id)) {
            return Err(report!(handling_failed(
                Some(http_code),
                "ecpay: QueryTrade/V2 answered for a different gwsr",
            )));
        }
        Ok(Some(detail))
    }
}

impl EcpayCreditDetail {
    /// The status of the payment, or `None` when the answer does not settle it.
    ///
    /// ECPay says to read the last record with a positive amount
    /// (https://developers.ecpay.com.tw/?p=2885). Without one, or once it was cancelled, the
    /// authorization is back to its own state.
    pub(super) fn attempt_status(&self) -> Option<AttemptStatus> {
        let last_capture = self
            .close_data
            .iter()
            .flatten()
            .rfind(|record| !record.is_refund())
            .map(|record| record.status);
        let state = match last_capture {
            None | Some(EcpayCreditStatus::Cancelled | EcpayCreditStatus::OperationCancelled) => {
                self.status?
            }
            Some(capture) => capture,
        };
        match state {
            // Queued counts as captured, as in the Capture flow.
            EcpayCreditStatus::ToBeClosed | EcpayCreditStatus::Closed => {
                Some(AttemptStatus::Charged)
            }
            EcpayCreditStatus::Authorized | EcpayCreditStatus::OperationCancelled => {
                Some(AttemptStatus::Authorized)
            }
            EcpayCreditStatus::Cancelled => Some(AttemptStatus::Voided),
            EcpayCreditStatus::NotAuthorized | EcpayCreditStatus::Unknown => None,
        }
    }
}

impl EcpayCloseRecord {
    pub(super) fn is_refund(&self) -> bool {
        self.amount.trim_start().starts_with('-')
    }
}

fn trim_leading_zeros(id: &str) -> &str {
    id.trim_start_matches('0')
}
