use super::*;

// =============================================================================
// AUTHORIZE — POST /Cashier/AioCheckOut/V5, submitted by the shopper's browser
// (https://developers.ecpay.com.tw/?p=2862)
// =============================================================================

/// The AIO create-order endpoint. ECPay requires the *browser* to form-POST here; a
/// server-side POST only returns ECPay's HTML page (seen on stage).
pub const CHECKOUT_PATH: &str = "/Cashier/AioCheckOut/V5";

/// `TradeDesc` is String(200) and `ItemName` String(400)
/// (https://developers.ecpay.com.tw/?p=2862).
const TRADE_DESC_MAX_CHARS: usize = 200;
const ITEM_NAME_MAX_CHARS: usize = 400;
/// `ItemName` separates items with `#` (https://developers.ecpay.com.tw/?p=2862).
const ITEM_NAME_SEPARATOR: &str = "#";
/// Used when the payment carries neither order details nor a description: both fields
/// are required and ECPay's FAQ recommends a fixed phrase for `ItemName`
/// (https://developers.ecpay.com.tw/?p=61944).
const DEFAULT_ITEM_NAME: &str = "Order";
const DEFAULT_TRADE_DESC: &str = "Online payment";

/// The AIO create-order parameters, unsigned. Field order follows the doc.
#[derive(Debug, Serialize)]
pub struct EcpayCheckoutParams {
    #[serde(rename = "MerchantID")]
    merchant_id: Secret<String>,
    #[serde(rename = "MerchantTradeNo")]
    pub(super) merchant_trade_no: EcpayMerchantTradeNo,
    #[serde(rename = "MerchantTradeDate")]
    merchant_trade_date: String,
    #[serde(rename = "PaymentType")]
    payment_type: EcpayPaymentType,
    #[serde(rename = "TotalAmount")]
    total_amount: EcpayAmount,
    #[serde(rename = "TradeDesc")]
    trade_desc: String,
    #[serde(rename = "ItemName")]
    item_name: String,
    /// Server-to-server notification URL (the webhook). Must differ from OrderResultURL.
    #[serde(rename = "ReturnURL")]
    return_url: String,
    /// After paying, ECPay POSTs the result fields from the shopper's browser here and lands
    /// the shopper on it: Hyperswitch's redirect-response route, which then syncs.
    #[serde(rename = "OrderResultURL")]
    order_result_url: String,
    /// The "back to shop" link on ECPay's pages, used when the shopper leaves without
    /// paying; it carries no payment result.
    #[serde(rename = "ClientBackURL")]
    client_back_url: String,
    #[serde(rename = "ChoosePayment")]
    choose_payment: EcpayChoosePayment,
    #[serde(rename = "EncryptType")]
    encrypt_type: EcpayEncryptType,
    #[serde(rename = "NeedExtraPaidInfo")]
    need_extra_paid_info: EcpayNeedExtraPaidInfo,
    #[serde(rename = "UnionPay")]
    union_pay: EcpayUnionPay,
}

pub type EcpayCheckoutRequest = EcpaySigned<EcpayCheckoutParams>;

type AuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes> TryFrom<&AuthorizeRouterData<T>> for EcpayCheckoutRequest {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(router_data: &AuthorizeRouterData<T>) -> Result<Self, Self::Error> {
        ensure_card_redirect(&router_data.request.payment_method_data)?;
        ensure_supported_capture_method(router_data.request.capture_method)?;
        let auth = EcpayAuthType::try_from(&router_data.connector_config)?;

        let return_url = router_data
            .request
            .get_webhook_url()
            .attach_printable("ecpay: ReturnURL (the payment-result notification) is required")?;
        let router_return_url = router_data
            .request
            .get_router_return_url()
            .attach_printable("ecpay: OrderResultURL brings the shopper back after paying")?;

        let description = router_data.resource_common_data.description.as_deref();
        let params = EcpayCheckoutParams {
            merchant_id: auth.merchant_id.clone(),
            merchant_trade_no: EcpayMerchantTradeNo::generate(),
            merchant_trade_date: to_ecpay_date_time(common_utils::date_time::now())?,
            payment_type: EcpayPaymentType::Aio,
            total_amount: EcpayAmount::from_money(&router_data.request.money)?,
            trade_desc: trade_desc(description),
            item_name: item_name(
                router_data.resource_common_data.order_details.as_deref(),
                description,
            ),
            return_url,
            order_result_url: router_return_url.clone(),
            client_back_url: router_return_url,
            choose_payment: EcpayChoosePayment::Credit,
            encrypt_type: EcpayEncryptType::Sha256,
            need_extra_paid_info: EcpayNeedExtraPaidInfo::Yes,
            union_pay: EcpayUnionPay::Hidden,
        };
        Self::sign(params, &auth.signing_keys)
    }
}

/// ECPay AIO takes the card on its own page: the payment method is the generic card
/// redirect, which is what Hyperswitch sends for `card_redirect` / `card_redirect`
/// (the same routing as `connectors/eron` for WebPay, #3005).
fn ensure_card_redirect<T: PaymentMethodDataTypes>(
    payment_method_data: &PaymentMethodData<T>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    let not_supported = || {
        report!(IntegrationError::NotImplemented(
            "ECPay AIO only supports PaymentMethodData::CardRedirect(CardRedirect {}): the \
             shopper enters the card on ECPay's hosted page"
                .to_string(),
            IntegrationErrorContext {
                doc_url: Some(CREATE_ORDER_DOC_URL.to_string()),
                ..Default::default()
            },
        ))
    };
    match payment_method_data {
        PaymentMethodData::CardRedirect(card_redirect) => match card_redirect {
            CardRedirectData::CardRedirect {} => Ok(()),
            CardRedirectData::Knet {}
            | CardRedirectData::Benefit {}
            | CardRedirectData::MomoAtm {}
            | CardRedirectData::Webpay {} => Err(not_supported()),
        },
        _ => Err(not_supported()),
    }
}

/// `TradeDesc`: the payment description, or a neutral phrase.
fn trade_desc(description: Option<&str>) -> String {
    description
        .map(|description| sanitize_text(description, TRADE_DESC_MAX_CHARS))
        .filter(|desc| !desc.is_empty())
        // TradeDesc is required (https://developers.ecpay.com.tw/?p=2862).
        .unwrap_or_else(|| DEFAULT_TRADE_DESC.to_string())
}

/// `ItemName`: the product names joined with `#`, else the description, else a neutral
/// phrase — sanitized and cut to 400 characters before signing.
fn item_name(
    order_details: Option<&[domain_types::payment_address::OrderDetailsWithAmount]>,
    description: Option<&str>,
) -> String {
    // A payment without order details has no product names to list.
    let products = order_details
        .unwrap_or_default()
        .iter()
        .map(|item| sanitize_text(&item.product_name, ITEM_NAME_MAX_CHARS))
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(ITEM_NAME_SEPARATOR);
    let name = if products.is_empty() {
        description
            .map(|description| sanitize_text(description, ITEM_NAME_MAX_CHARS))
            .unwrap_or_default()
    } else {
        products
    };
    let name: String = name.chars().take(ITEM_NAME_MAX_CHARS).collect();
    if name.is_empty() {
        DEFAULT_ITEM_NAME.to_string()
    } else {
        name
    }
}

/// Validates the request before the local flow runs, so a bad config or request fails as
/// an `IntegrationError`.
pub fn validate_authorize_request<T: PaymentMethodDataTypes>(
    router_data: &AuthorizeRouterData<T>,
) -> Result<(), error_stack::Report<IntegrationError>> {
    EcpayCheckoutRequest::try_from(router_data).map(|_| ())
}

/// The Authorize flow, handled locally: no request is sent to ECPay. The signed form is
/// returned as `RedirectForm::Form` and the shopper's browser POSTs it to ECPay.
pub fn handle_authorize_response<T: PaymentMethodDataTypes>(
    data: &AuthorizeRouterData<T>,
    _event_builder: Option<&mut common_utils::events::Event>,
    _res: domain_types::router_response_types::Response,
) -> common_utils::errors::CustomResult<AuthorizeRouterData<T>, ConnectorError> {
    let request = EcpayCheckoutRequest::try_from(data).change_context(handling_failed(
        None,
        "ecpay: failed to build the checkout form",
    ))?;
    let merchant_trade_no = request.params.merchant_trade_no.clone().into_string();
    let form_fields = request.into_form_fields().change_context(handling_failed(
        None,
        "ecpay: failed to encode the checkout form",
    ))?;

    // The checkout host comes from the configured base URL (sandbox / production).
    let base_url = data
        .resource_common_data
        .connectors
        .ecpay
        .base_url
        .trim_end_matches('/');

    let mut router_data = data.clone();
    router_data.response = Ok(PaymentsResponseData::TransactionResponse {
        // ECPay has no id of its own until the browser submits the form; the MerchantTradeNo
        // is what it will know the order by, so it is the connector transaction id of every
        // flow.
        resource_id: ResponseId::ConnectorTransactionId(merchant_trade_no),
        redirection_data: Some(Box::new(RedirectForm::Form {
            endpoint: format!("{base_url}{CHECKOUT_PATH}"),
            method: common_utils::Method::Post,
            form_fields,
        })),
        connector_metadata: None,
        mandate_reference: None,
        network_txn_id: None,
        network_txn_link_id: None,
        connector_response_reference_id: None,
        incremental_authorization_allowed: None,
        splits: None,
        status_code: 200, // no HTTP call: the flow is local
        payment_account_reference: None,
    });
    // No connector response exists to compare against, so no integrity object is set; the
    // amount is checked on PSync against what ECPay reports.
    router_data.resource_common_data.status = AttemptStatus::AuthenticationPending;
    Ok(router_data)
}
