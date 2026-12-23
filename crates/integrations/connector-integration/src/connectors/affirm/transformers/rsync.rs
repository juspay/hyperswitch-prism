use super::*;

// ===== RSYNC =====
// GET /api/v1/transactions/{id}?expand=events
// Match THIS refund by its own event id (Affirm allows multiple partial refunds, each
// its own `refund` event) and resolve terminal states so a refund never polls forever.

#[derive(Debug, Deserialize, Serialize)]
pub struct AffirmRSyncResponse {
    pub id: String,
    pub status: AffirmTransactionStatus,
    pub amount_refunded: Option<MinorUnit>,
    pub events: Option<Vec<AffirmEvent>>,
}

impl TryFrom<ResponseRouterData<AffirmRSyncResponse, Self>>
    for RouterDataV2<RSync, RefundFlowData, RefundSyncData, RefundsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(item: ResponseRouterData<AffirmRSyncResponse, Self>) -> Result<Self, Self::Error> {
        let connector_refund_id = item.router_data.request.connector_refund_id.clone();

        // Match THIS refund by its own event id — not just "any refund event" — so a
        // second partial refund isn't reported complete off the first refund's event.
        let this_refund_settled = item.response.events.as_ref().is_some_and(|events| {
            events
                .iter()
                .any(|event| event.event_type == "refund" && event.id == connector_refund_id)
        });

        let refund_status = match (this_refund_settled, &item.response.status) {
            // This refund's own event is present, or the whole transaction is refunded.
            (true, _) | (_, AffirmTransactionStatus::Refunded) => RefundStatus::Success,
            // Terminal states in which this refund can never settle (a voided loan was
            // never captured; a declined transaction never funded) — resolve as Failure
            // instead of polling Pending indefinitely.
            (_, AffirmTransactionStatus::Declined | AffirmTransactionStatus::Voided) => {
                RefundStatus::Failure
            }
            _ => RefundStatus::Pending,
        };

        Ok(Self {
            response: Ok(RefundsResponseData {
                connector_refund_id,
                refund_status,
                status_code: item.http_code,
                acquirer_reference_number: None,
            }),
            ..item.router_data.clone()
        })
    }
}
