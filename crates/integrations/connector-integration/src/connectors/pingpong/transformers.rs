//! PingPong Checkout v4 transformers.
//!
//! Shared plumbing (credentials, signed envelope, signature, status vocabulary)
//! lives in [`common`]. Per-flow request/response types are split into sibling
//! modules, following the `novalnet/transformers/` layout.
//!
//! Wire contract: `grace/rulesbook/codegen/references/pingpong/technical_specification.md`.

mod authorize;
mod capture;
mod common;
mod psync;
mod refund;
mod rsync;
mod void;
pub(crate) mod webhooks;

pub use authorize::*;
pub use capture::{PingpongCaptureRequest, PingpongCaptureResponse, CAPTURE_PATH};
pub(crate) use common::verify_api_response;
pub use common::{
    FlexibleBizContent, PingpongAuthType, PingpongOperationStatus, PingpongPaymentStatus,
    PingpongRequestEnvelope, PingpongResponseEnvelope,
};
pub use psync::{PingpongPaymentQueryRequest, PingpongPaymentQueryResponse, PAYMENT_QUERY_PATH};
pub use refund::{PingpongRefundRequest, PingpongRefundResponse, REFUND_PATH};
pub use rsync::{PingpongRefundQueryRequest, PingpongRefundQueryResponse, REFUND_QUERY_PATH};
pub use void::{PingpongVoidRequest, PingpongVoidResponse, VOID_PATH};

use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

/// PingPong error envelope. Known codes:
/// `000000` success, `001000` query-ok, `002000` processing,
/// `500000` internal gateway error ("Error on the internal gateway"),
/// `500008` no available payment channel.
///
/// `bizContent` may arrive as a JSON string OR an object; it is kept as a
/// loosely typed value so either encoding deserializes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingpongErrorResponse {
    pub code: Option<String>,
    pub description: Option<String>,
    pub sign: Option<Secret<String>>,
    #[serde(rename = "signType")]
    pub sign_type: Option<String>,
    #[serde(rename = "accId")]
    pub acc_id: Option<Secret<String>>,
    #[serde(rename = "clientId")]
    pub client_id: Option<Secret<String>>,
    #[serde(rename = "bizContent")]
    pub biz_content: Option<Secret<serde_json::Value>>,
}

impl PingpongErrorResponse {
    /// Resolve code/message using the outer `code`/`description` first, then
    /// any in-band detail inside `bizContent`. Missing values become the
    /// NO_ERROR_CODE / NO_ERROR_MESSAGE sentinels - never empty strings.
    pub fn error_code_and_message(&self) -> (String, String) {
        let biz = self.biz_content_detail();

        let code = self
            .code
            .clone()
            .or(biz.0)
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_CODE.to_string());
        let message = self
            .description
            .clone()
            .or(biz.1)
            .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.to_string());

        (code, message)
    }

    pub fn reason(&self) -> Option<String> {
        self.description
            .clone()
            .or_else(|| self.biz_content_detail().1)
    }

    /// `bizContent` may be a compact JSON string or an object. Pull any
    /// `resultCode`/`code` and `resultMsg`/`description`/`message` out of it
    /// when present.
    fn biz_content_detail(&self) -> (Option<String>, Option<String>) {
        let value = match self.biz_content.as_ref().map(PeekInterface::peek) {
            Some(serde_json::Value::String(s)) => serde_json::from_str::<serde_json::Value>(s)
                .ok()
                .unwrap_or(serde_json::Value::Null),
            Some(other) => other.clone(),
            None => return (None, None),
        };

        let obj = match value.as_object() {
            Some(obj) => obj,
            None => return (None, None),
        };

        let code = ["resultCode", "code"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_str()).map(str::to_string));
        let message = ["resultMsg", "description", "message", "msg"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_str()).map(str::to_string));

        (code, message)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
