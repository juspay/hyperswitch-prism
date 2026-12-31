//! ECPay AIO request/response transformers.
//!
//! ECPay AIO is a **hosted payment page**: the shopper's browser form-POSTs the order to
//! ECPay, types the card on ECPay's page, and the result comes back asynchronously through a
//! server-to-server notification and the query API. The merchant never sees a PAN.
//! (https://developers.ecpay.com.tw/?p=2862)
//!
//! | Flow | ECPay API | Notes |
//! |---|---|---|
//! | Authorize | `POST /Cashier/AioCheckOut/V5` | Built locally and returned as a redirect form |
//! | PSync, until the order is paid | `POST /Cashier/QueryTradeInfo/V5` | `name=value&…` body, signed |
//! | PSync of a paid order | `POST /CreditDetail/QueryTrade/V2` | JSON body, unsigned |
//! | Capture / Void / Refund | `POST /CreditDetail/DoAction` (`C` / `N` / `R`) | `name=value&…` body, unsigned |
//! | RSync | `POST /CreditDetail/QueryTrade/V2` | JSON body, unsigned |
//! | Webhook | payment-result notification (ReturnURL) | form body, signed |
//!
//! Every request is authenticated by a `CheckMacValue` signature over its own fields
//! ([`generate_check_mac_value`]); there is no HTTP auth header.
//!
//! Identifiers: ECPay knows a payment by the merchant's `MerchantTradeNo` (sent at Authorize,
//! used as the connector transaction id in every flow). It assigns its own `TradeNo` when the
//! order reaches it, and the card authorization serial `gwsr` when the card is authorized.
//! Capture, Void, Refund and later syncs need them, so PSync records them in
//! `connector_metadata` and a paid notification returns them as `connector_feature_data`
//! ([`EcpayConnectorMetadata`]): the notification and the browser redirect arrive in no fixed
//! order, and a caller may apply the notification without syncing.
//!
//! Capture: a paid order is *authorized* ([`PAID_ATTEMPT_STATUS`]), and only manual capture is
//! supported. ECPay can still capture an order by itself (the account's daily auto-close). No
//! request asks for that, so a payment sync is what reports it.

use std::collections::{BTreeMap, HashMap};

use common_enums::{AttemptStatus, Currency, RefundStatus};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    crypto,
    pii::SecretSerdeValue,
    types::{MinorUnit, Money},
};
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        EventType, PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext, WebhookError,
    },
    payment_method_data::{CardRedirectData, PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{
        CaptureIntegrityObject, PaymentSynIntegrityObject, PaymentVoidIntegrityObject,
        RefundIntegrityObject, RefundSyncIntegrityObject,
    },
    router_response_types::RedirectForm,
};
use error_stack::{report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use crate::{connectors::ecpay::EcpayRouterData, types::ResponseRouterData};

mod authorize;
mod common;
mod credit_detail;
mod do_action;
mod psync;
mod rsync;
mod utils;
mod webhooks;

pub use authorize::*;
pub use common::*;
pub use credit_detail::*;
pub use do_action::*;
pub use psync::*;
pub use rsync::*;
pub use utils::*;
pub use webhooks::*;

/// Display name used in `IntegrationError::NotSupported { connector }`.
pub(super) const ECPAY: &str = "ecpay";

// Documentation pages cited in error contexts (Chinese pages are authoritative; the English
// ones lag behind and contain known errors).
pub(super) const CREATE_ORDER_DOC_URL: &str = "https://developers.ecpay.com.tw/?p=2862";
pub(super) const DO_ACTION_DOC_URL: &str = "https://developers.ecpay.com.tw/?p=2885";
pub(super) const CREDIT_DETAIL_DOC_URL: &str = "https://developers.ecpay.com.tw/?p=2894";
