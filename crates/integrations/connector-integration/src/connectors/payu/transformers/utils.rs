use super::*;

pub fn is_upi_collect_flow<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    request: &PaymentsAuthorizeData<T>,
) -> bool {
    // Check if the payment method is UPI Collect
    matches!(
        request.payment_method_data,
        PaymentMethodData::Upi(UpiData::UpiCollect(_))
    )
}

/// Returns true if the payment is a wallet redirect flow (not UPI, not card).
/// For wallet redirect flows, PayU responds with an HTML page, not JSON.
pub fn is_wallet_redirect_flow<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    request: &PaymentsAuthorizeData<T>,
) -> bool {
    matches!(request.payment_method_data, PaymentMethodData::Wallet(_))
}

/// Returns true if the payment is a netbanking redirect flow.
/// For netbanking redirect flows, PayU also responds with an HTML page.
pub fn is_netbanking_redirect_flow<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    request: &PaymentsAuthorizeData<T>,
) -> bool {
    matches!(
        request.payment_method_data,
        PaymentMethodData::BankRedirect(BankRedirectData::Netbanking { .. })
    )
}
