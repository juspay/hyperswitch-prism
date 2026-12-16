//! GlobalpaymentsHeartland (Global Payments — Heartland *Portico* gateway) transformers.
//!
//! Portico is a **SOAP 1.1 / XML** gateway with a single RPC endpoint
//! (`PosGatewayService.asmx` → `DoTransaction`). Every flow POSTs the same envelope to
//! the same URL; the operation is selected by the name of the single child element
//! inside `<Ver1.0><Transaction>`.
//!
//! Five things this module deliberately gets right, because they are the easy things to
//! get wrong (all verified against the CERT gateway):
//!
//! 1. Amounts are **major-unit decimal strings** (`"10.00"`), never minor units.
//! 2. Every response is **HTTP 200**; status is read from the body through a two-level
//!    gate — `Ver1.0/Header/GatewayRspCode` first, then the issuer `RspCode` (which only
//!    exists on the auth-bearing `Credit*` transactions).
//! 3. When `GatewayRspCode != 0` there is **no `<Transaction>` element at all**, so the
//!    transaction field is always `Option<…>`.
//! 4. `CreditAddToBatch` (capture), `CreditVoid` (void) and `CreditReturn` (refund)
//!    answer with an **empty element**. Success is `GatewayRspCode == 0` and nothing
//!    else — those responses are modelled header-only.
//! 5. 3DS is **external pass-through only**: a `<Secure3D>` block inside `Block1`. No
//!    redirect, no ACS URL, no second leg. The element is omitted entirely for non-3DS.

use common_enums::{AttemptStatus, RefundStatus};
use common_utils::types::StringMajorUnit;
use domain_types::{
    connector_flow::{Authorize, Capture, PSync, RSync, Refund, Void},
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCaptureData,
        PaymentsResponseData, PaymentsSyncData, RefundFlowData, RefundSyncData, RefundsData,
        RefundsResponseData, ResponseId,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
};
use error_stack::Report;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

use super::{GlobalpaymentsHeartlandAmountConvertor, GlobalpaymentsHeartlandRouterData};
use crate::types::ResponseRouterData;

mod common;
mod psync;
mod refund;
mod rsync;
mod utils;
mod void;

pub use common::*;
pub use psync::*;
pub use refund::*;
pub use rsync::*;
use utils::*;
pub use void::*;
/// Sent on **authorizations only**. Without it Portico rejects a repeated same-amount
/// authorization as a duplicate instead of approving it, which blocks legitimate repeat
/// purchases. It is deliberately NOT sent on refunds, where that same duplicate check is the
/// only protection against paying out twice -- see `GlobalpaymentsHeartlandRefundBlock1`.
///
/// Whether merchants should control this per request or per account is worth revisiting;
/// today it is pinned for the authorization path only.
const ALLOW_DUP: &str = "Y";
/// Card-not-present e-commerce: the card is not physically present …
const CARD_PRESENT: &str = "N";
/// … and there is no card reader.
const READER_PRESENT: &str = "N";

/// `Secure3D/Version` when the authentication carries no message version. The schema
/// declares `2` as the default, so this matches the gateway's own assumption.
const SECURE_3D_DEFAULT_VERSION: &str = "2";

/// Normalise an ECI to Portico's `eciType`.
///
/// `eciType` is `xs:string` with `xs:length value="1"` and `xs:pattern value="[0-9]"` — a
/// **single** digit. 3DS servers almost universally emit two digits (`05`, `06`, `02`), so
/// the leading zero has to come off or Portico rejects the whole message at schema
/// validation, before it ever reaches the issuer.
///
/// Anything that is not a 1- or 2-digit number is surfaced as an error rather than
/// truncated: silently reshaping an unrecognised ECI would assert an authentication outcome
/// the 3DS server never reported.
fn normalize_eci(eci: &str) -> Result<String, Report<IntegrationError>> {
    // Match on the characters, not on byte length with an empty-string sentinel. A single
    // ASCII digit passes through; a zero-padded pair drops the leading zero. Everything else --
    // including multi-byte input and two-digit values that are not zero-padded -- falls to the
    // error below rather than being reshaped.
    let mut chars = eci.trim().chars();
    let normalized = match (chars.next(), chars.next(), chars.next()) {
        (Some(d), None, _) if d.is_ascii_digit() => Some(d),
        (Some('0'), Some(d), None) if d.is_ascii_digit() => Some(d),
        _ => None,
    };

    if let Some(digit) = normalized {
        return Ok(digit.to_string());
    }

    Err(error_stack::report!(IntegrationError::InvalidDataFormat {
        field_name: "authentication_data.eci",
        context: IntegrationErrorContext {
            additional_context: Some(format!(
                "globalpayments_heartland: ECI {eci:?} is not a single digit. Portico's eciType \
                 is xs:length 1 with pattern [0-9]; only a bare digit (5) or a zero-padded \
                 digit (05) can be sent."
            )),
            ..Default::default()
        },
    }))
}

/// Map a 3DS message version onto Portico's `Secure3D/Version` enum.
///
/// The enum encodes the **3DS 2.x minor** version, not a semantic major:
///
/// | Value | Protocol            | Value | Protocol            |
/// |-------|---------------------|-------|---------------------|
/// | `1`   | 3DS 1.x (withdrawn) | `6`   | 3DS 2.6             |
/// | `2`   | 3DS **2.2**         | `7`   | 3DS 2.7             |
/// | `3`   | 3DS **2.3**         | `8`   | 3DS 2.8             |
/// | `4`   | 3DS 2.4             | `9`   | 3DS 2.9             |
/// | `5`   | 3DS 2.5             |       |                     |
///
/// So `2.3.1` must be sent as `3`, not `2`. Mapping the major version instead would report
/// every 2.x as 2.2 — schema-valid, and therefore silently wrong on the wire.
///
/// 3DS 2.0 and 2.1 have no value of their own (`1` is taken by the withdrawn v1), so they
/// map to `2`, which is also the schema default.
///
/// 3DS 1.x is refused outright. Portico carries v1 results in the separate
/// `SecureECommerce` block, which this connector does not implement, so emitting
/// `Version = 1` here would send a value the gateway documents as unsupported.
fn secure_3d_version(
    message_version: Option<&common_utils::types::SemanticVersion>,
) -> Result<String, Report<IntegrationError>> {
    let Some(version) = message_version else {
        return Ok(SECURE_3D_DEFAULT_VERSION.to_string());
    };

    match (version.get_major(), version.get_minor()) {
        (1, _) => Err(error_stack::report!(IntegrationError::NotImplemented(
            "globalpayments_heartland: 3DS 1.x is not supported by Portico. Its Secure3D block \
             carries 3DS 2.x only; v1 results belong in the SecureECommerce block, which this \
             connector does not implement."
                .to_string(),
            IntegrationErrorContext::default(),
        ))),
        // 2.0 and 2.1 have no enum value of their own; 2.2 is the value `2`.
        (2, 0..=2) => Ok(SECURE_3D_DEFAULT_VERSION.to_string()),
        (2, minor @ 3..=9) => Ok(minor.to_string()),
        // No 3DS 2.10+ exists. Fall back to the schema default rather than fail an otherwise
        // valid authentication over a version the enum simply has no room for.
        (2, _) => Ok(SECURE_3D_DEFAULT_VERSION.to_string()),
        (other, _) => Err(error_stack::report!(IntegrationError::InvalidDataFormat {
            field_name: "authentication_data.message_version",
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "globalpayments_heartland: 3DS major version {other} has no Secure3D/Version \
                     mapping; the enum covers 3DS 1.x and 2.2-2.9 only."
                )),
                ..Default::default()
            },
        })),
    }
}

/// Error response type used by `ConnectorCommon::build_error_response`. Portico never
/// answers with anything but HTTP 200 on the verified paths, so this only fires for a
/// transport-level surprise; it still parses the gateway header when one is present.
pub type GlobalpaymentsHeartlandErrorResponse = GlobalpaymentsHeartlandAckEnvelope;

// =============================================================================
// SHARED REQUEST FRAGMENTS
// =============================================================================

/// `Block1/CardData/ManualEntry`. `ExpYear` is **4 digits** (`2030`), not 2.
#[derive(Debug, Clone, Serialize)]
#[serde(rename = "ManualEntry")]
pub struct GlobalpaymentsHeartlandManualEntry {
    #[serde(rename = "CardNbr")]
    pub card_nbr: Secret<String>,
    #[serde(rename = "ExpMonth")]
    pub exp_month: Secret<String>,
    #[serde(rename = "ExpYear")]
    pub exp_year: Secret<String>,
    #[serde(rename = "CVV2", skip_serializing_if = "Option::is_none")]
    pub cvv2: Option<Secret<String>>,
    #[serde(rename = "CardPresent")]
    pub card_present: &'static str,
    #[serde(rename = "ReaderPresent")]
    pub reader_present: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename = "CardData")]
pub struct GlobalpaymentsHeartlandCardData {
    #[serde(rename = "ManualEntry")]
    pub manual_entry: GlobalpaymentsHeartlandManualEntry,
}

/// Optional AVS / cardholder block. Omitted entirely when no billing data is available —
/// every verified pre-flight call omitted it and still approved.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename = "CardHolderData")]
pub struct GlobalpaymentsHeartlandCardHolderData {
    #[serde(
        rename = "CardHolderFirstName",
        skip_serializing_if = "Option::is_none"
    )]
    pub card_holder_first_name: Option<Secret<String>>,
    #[serde(rename = "CardHolderLastName", skip_serializing_if = "Option::is_none")]
    pub card_holder_last_name: Option<Secret<String>>,
    #[serde(rename = "CardHolderAddr", skip_serializing_if = "Option::is_none")]
    pub card_holder_addr: Option<Secret<String>>,
    #[serde(rename = "CardHolderCity", skip_serializing_if = "Option::is_none")]
    pub card_holder_city: Option<Secret<String>>,
    #[serde(rename = "CardHolderState", skip_serializing_if = "Option::is_none")]
    pub card_holder_state: Option<Secret<String>>,
    #[serde(rename = "CardHolderZip", skip_serializing_if = "Option::is_none")]
    pub card_holder_zip: Option<Secret<String>>,
    #[serde(rename = "CardHolderEmail", skip_serializing_if = "Option::is_none")]
    pub card_holder_email: Option<Secret<String>>,
    #[serde(rename = "CardHolderPhone", skip_serializing_if = "Option::is_none")]
    pub card_holder_phone: Option<Secret<String>>,
}

impl GlobalpaymentsHeartlandCardHolderData {
    fn is_empty(&self) -> bool {
        self.card_holder_first_name.is_none()
            && self.card_holder_last_name.is_none()
            && self.card_holder_addr.is_none()
            && self.card_holder_city.is_none()
            && self.card_holder_state.is_none()
            && self.card_holder_zip.is_none()
            && self.card_holder_email.is_none()
            && self.card_holder_phone.is_none()
    }
}

/// External 3DS pass-through. Portico hosts no challenge and returns no redirect: the
/// authentication already happened elsewhere and its results ride along here.
///
/// Child order is the verified `xs:sequence`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename = "Secure3D")]
pub struct GlobalpaymentsHeartlandSecure3D {
    /// `Secure3D/Version` enum value — see [`secure_3d_version`]. Optional in the schema
    /// (default `2`), always sent here so the version is explicit on the wire.
    #[serde(rename = "Version")]
    pub version: String,
    /// CAVV / AEVV / UCAF. **Optional** in the schema (`minOccurs="0"`): a frictionless or
    /// attempted authentication can carry an ECI with no cryptogram.
    ///
    /// Sent as a bare element with no `EncodingType` attribute. The published schema docs
    /// describe one (defaulting to `base64`), but the deployed cert gateway rejects it —
    /// `Message failed validation. The 'EncodingType' attribute is not declared.` — so the
    /// value is always base64 by convention, not by declaration.
    #[serde(
        rename = "AuthenticationValue",
        skip_serializing_if = "Option::is_none"
    )]
    pub authentication_value: Option<Secret<String>>,
    /// **Required** by the schema (`minOccurs="1"`), so it is not optional here. Always a
    /// single digit — see [`normalize_eci`].
    #[serde(rename = "ECI")]
    pub eci: String,
    #[serde(
        rename = "DirectoryServerTxnId",
        skip_serializing_if = "Option::is_none"
    )]
    pub directory_server_txn_id: Option<String>,
}

/// `CreditAuth`/`CreditSale` `Block1`.
///
/// **Field order is load-bearing**: the XSD declares an `xs:sequence`
/// (`AllowDup`, `Amt`, `CardData`, `CardHolderData`, `Secure3D`) and quick-xml serialises
/// in declaration order. Reordering these gets the request rejected.
#[derive(Debug, Clone, Serialize)]
#[serde(rename = "Block1")]
pub struct GlobalpaymentsHeartlandPaymentBlock1 {
    #[serde(rename = "AllowDup")]
    pub allow_dup: &'static str,
    #[serde(rename = "Amt")]
    pub amt: StringMajorUnit,
    #[serde(rename = "CardData")]
    pub card_data: GlobalpaymentsHeartlandCardData,
    #[serde(rename = "CardHolderData", skip_serializing_if = "Option::is_none")]
    pub card_holder_data: Option<GlobalpaymentsHeartlandCardHolderData>,
    #[serde(rename = "Secure3D", skip_serializing_if = "Option::is_none")]
    pub secure_3d: Option<GlobalpaymentsHeartlandSecure3D>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GlobalpaymentsHeartlandCreditBody {
    #[serde(rename = "Block1")]
    pub block1: GlobalpaymentsHeartlandPaymentBlock1,
}

/// The single child of `<Transaction>` on an authorization.
///
/// `CreditAuth` and `CreditSale` are byte-identical apart from the element name, so the
/// same `Block1` builder serves both; the variant is chosen by `capture_method`.
#[derive(Debug, Clone, Serialize)]
pub enum GlobalpaymentsHeartlandPaymentTransaction {
    /// Manual capture — leaves an open authorization for `CreditAddToBatch`.
    #[serde(rename = "CreditAuth")]
    CreditAuth(GlobalpaymentsHeartlandCreditBody),
    /// Auto capture — enters the open batch immediately.
    #[serde(rename = "CreditSale")]
    CreditSale(GlobalpaymentsHeartlandCreditBody),
}

// =============================================================================
// AUTHORIZE
// =============================================================================

/// Authorize request: `CreditAuth` (manual capture) or `CreditSale` (auto capture).
#[derive(Debug, Clone, Serialize)]
pub struct GlobalpaymentsHeartlandPaymentsRequest {
    pub header: GlobalpaymentsHeartlandRequestHeader,
    pub transaction: GlobalpaymentsHeartlandPaymentTransaction,
}

impl super::super::macros::GetSoapXml for GlobalpaymentsHeartlandPaymentsRequest {
    fn to_soap_xml(&self) -> String {
        to_pos_request_envelope(&self.header, &self.transaction)
    }
}

type AuthorizeRouterData<T> =
    RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<GlobalpaymentsHeartlandRouterData<AuthorizeRouterData<T>, T>>
    for GlobalpaymentsHeartlandPaymentsRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsHeartlandRouterData<AuthorizeRouterData<T>, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let auth = GlobalpaymentsHeartlandAuthType::try_from(&router_data.connector_config)?;

        let card = match &request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(error_stack::report!(IntegrationError::NotImplemented(
                    "Only card payments are supported by globalpayments_heartland".to_string(),
                    IntegrationErrorContext::default(),
                )))
            }
        };

        let amt = GlobalpaymentsHeartlandAmountConvertor::convert(&request.money)?;

        let manual_entry = GlobalpaymentsHeartlandManualEntry {
            card_nbr: Secret::new(card.card_number.peek().to_string()),
            exp_month: card.get_card_expiry_month_2_digit()?,
            // Portico wants the full four digits (`2030`).
            exp_year: card.get_expiry_year_4_digit(),
            cvv2: Some(card.card_cvc.clone()),
            card_present: CARD_PRESENT,
            reader_present: READER_PRESENT,
        };

        let common = &router_data.resource_common_data;
        let card_holder_data = GlobalpaymentsHeartlandCardHolderData {
            card_holder_first_name: common.get_optional_billing_first_name(),
            card_holder_last_name: common.get_optional_billing_last_name(),
            card_holder_addr: common.get_optional_billing_line1(),
            card_holder_city: common.get_optional_billing_city(),
            card_holder_state: common.get_optional_billing_state(),
            card_holder_zip: common.get_optional_billing_zip(),
            card_holder_email: request
                .email
                .clone()
                .or_else(|| common.get_optional_billing_email())
                .map(|email| Secret::new(email.peek().to_string())),
            card_holder_phone: common.get_optional_billing_phone_number(),
        };
        // The whole element is optional; sending an empty one is not verified, so it is
        // omitted rather than emitted blank.
        let card_holder_data = (!card_holder_data.is_empty()).then_some(card_holder_data);

        // `<Secure3D>` is emitted only when external authentication results are actually
        // present. There is no redirect leg for this connector: 3DS here means the
        // authentication already completed elsewhere.
        //
        // The gate is the **ECI**, not the cryptogram. `ECI` is the one required child of
        // `Secure3DType`; `AuthenticationValue` is optional. Gating on the CAVV instead would
        // both drop a frictionless/attempted result that has an ECI but no cryptogram, and
        // let a CAVV-without-ECI through as schema-invalid XML.
        let secure_3d = request
            .authentication_data
            .as_ref()
            .and_then(|auth_data| auth_data.eci.as_ref().map(|eci| (auth_data, eci)))
            .map(|(auth_data, eci)| {
                // Mastercard Identity Check requires the directory-server transaction id on
                // the authorization. Assert this only when the network is actually known —
                // `card_network` is frequently absent, and guessing must not fail a payment.
                if auth_data.ds_trans_id.is_none()
                    && card.card_network == Some(common_enums::CardNetwork::Mastercard)
                {
                    return Err(error_stack::report!(
                        IntegrationError::MissingRequiredField {
                            field_name: "authentication_data.ds_transaction_id",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "globalpayments_heartland: Portico requires \
                                     Secure3D/DirectoryServerTxnId for Mastercard Identity \
                                     Check authorizations."
                                        .to_string(),
                                ),
                                ..Default::default()
                            },
                        }
                    ));
                }

                Ok::<_, Report<IntegrationError>>(GlobalpaymentsHeartlandSecure3D {
                    version: secure_3d_version(auth_data.message_version.as_ref())?,
                    authentication_value: auth_data.cavv.clone(),
                    eci: normalize_eci(eci)?,
                    directory_server_txn_id: auth_data.ds_trans_id.clone(),
                })
            })
            .transpose()?;

        let body = GlobalpaymentsHeartlandCreditBody {
            block1: GlobalpaymentsHeartlandPaymentBlock1 {
                allow_dup: ALLOW_DUP,
                amt,
                card_data: GlobalpaymentsHeartlandCardData { manual_entry },
                card_holder_data,
                secure_3d,
            },
        };

        let transaction = if request.is_auto_capture() {
            GlobalpaymentsHeartlandPaymentTransaction::CreditSale(body)
        } else {
            GlobalpaymentsHeartlandPaymentTransaction::CreditAuth(body)
        };

        Ok(Self {
            header: GlobalpaymentsHeartlandRequestHeader::new(auth.secret_api_key),
            transaction,
        })
    }
}

/// Body of a `<CreditAuth>` / `<CreditSale>` response element.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandCreditResponseBody {
    /// Issuer response code. `00` = APPROVAL, `85` = CARD OK.
    #[serde(rename = "RspCode")]
    pub rsp_code: Option<String>,
    #[serde(rename = "RspText")]
    pub rsp_text: Option<String>,
    #[serde(rename = "AuthCode")]
    pub auth_code: Option<String>,
    #[serde(rename = "AVSRsltCode")]
    pub avs_rslt_code: Option<String>,
    #[serde(rename = "CVVRsltCode")]
    pub cvv_rslt_code: Option<String>,
    #[serde(rename = "RefNbr")]
    pub ref_nbr: Option<String>,
    #[serde(rename = "CardType")]
    pub card_type: Option<String>,
    #[serde(rename = "CardBrandTxnId")]
    pub card_brand_txn_id: Option<String>,
}

impl GlobalpaymentsHeartlandCreditResponseBody {
    fn is_approved(&self) -> bool {
        matches!(
            self.rsp_code.as_deref(),
            Some(ISSUER_RSP_CODE_APPROVAL) | Some(ISSUER_RSP_CODE_CARD_OK)
        )
    }
}

/// `<Transaction>` on an authorization: exactly one of the two elements is present.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GlobalpaymentsHeartlandCreditTransaction {
    #[serde(rename = "CreditAuth")]
    pub credit_auth: Option<GlobalpaymentsHeartlandCreditResponseBody>,
    #[serde(rename = "CreditSale")]
    pub credit_sale: Option<GlobalpaymentsHeartlandCreditResponseBody>,
}

impl GlobalpaymentsHeartlandCreditTransaction {
    fn body(&self) -> Option<&GlobalpaymentsHeartlandCreditResponseBody> {
        self.credit_auth.as_ref().or(self.credit_sale.as_ref())
    }
}

pub type GlobalpaymentsHeartlandPaymentsResponse =
    GlobalpaymentsHeartlandEnvelope<GlobalpaymentsHeartlandCreditTransaction>;

impl<T: PaymentMethodDataTypes>
    TryFrom<ResponseRouterData<GlobalpaymentsHeartlandPaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GlobalpaymentsHeartlandPaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let header = response.header();
        let is_auto_capture = item.router_data.request.is_auto_capture();

        // Level 1 — gateway. A rejection carries no `<Transaction>` at all.
        if !header.is_gateway_accepted() {
            let status = AttemptStatus::Failure;
            return Ok(Self {
                response: Err(payment_error_response(
                    header,
                    header.error_code(),
                    header.error_message(),
                    item.http_code,
                    status,
                )),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data.clone()
                },
                ..item.router_data
            });
        }

        // Level 2 — issuer.
        let body = response
            .transaction()
            .and_then(GlobalpaymentsHeartlandCreditTransaction::body)
            .ok_or_else(|| {
                crate::utils::response_deserialization_fail(
                    item.http_code,
                    "globalpayments_heartland: gateway accepted the request but the response carried no CreditAuth/CreditSale element.",
                )
            })?;

        if !body.is_approved() {
            let status = if is_auto_capture {
                AttemptStatus::Failure
            } else {
                AttemptStatus::AuthorizationFailed
            };
            return Ok(Self {
                response: Err(payment_error_response(
                    header,
                    body.rsp_code
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_CODE.to_string()),
                    body.rsp_text
                        .clone()
                        .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
                    item.http_code,
                    status,
                )),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data.clone()
                },
                ..item.router_data
            });
        }

        // `connector_transaction_id` always comes from the *header*, never from the
        // transaction body.
        let connector_transaction_id = header.gateway_txn_id.clone().ok_or_else(|| {
            crate::utils::response_deserialization_fail(
                item.http_code,
                "globalpayments_heartland: approved response missing Header/GatewayTxnId.",
            )
        })?;

        let status = if is_auto_capture {
            AttemptStatus::Charged
        } else {
            AttemptStatus::Authorized
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(connector_transaction_id),
                // Portico never returns a redirect: external 3DS only.
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: body.card_brand_txn_id.clone(),
                network_txn_link_id: None,
                connector_response_reference_id: body.ref_nbr.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}

// =============================================================================
// CAPTURE — `CreditAddToBatch`
// =============================================================================

/// `<CreditAddToBatch>` — note it does **not** nest in a `Block1` (unlike `CreditReturn`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename = "CreditAddToBatch")]
pub struct GlobalpaymentsHeartlandCreditAddToBatch {
    #[serde(rename = "GatewayTxnId")]
    pub gateway_txn_id: String,
    #[serde(rename = "Amt")]
    pub amt: StringMajorUnit,
}

#[derive(Debug, Clone, Serialize)]
pub struct GlobalpaymentsHeartlandCaptureRequest {
    pub header: GlobalpaymentsHeartlandRequestHeader,
    pub transaction: GlobalpaymentsHeartlandCreditAddToBatch,
}

impl super::super::macros::GetSoapXml for GlobalpaymentsHeartlandCaptureRequest {
    fn to_soap_xml(&self) -> String {
        to_pos_request_envelope(&self.header, &self.transaction)
    }
}

type CaptureRouterData =
    RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<GlobalpaymentsHeartlandRouterData<CaptureRouterData, T>>
    for GlobalpaymentsHeartlandCaptureRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: GlobalpaymentsHeartlandRouterData<CaptureRouterData, T>,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let auth = GlobalpaymentsHeartlandAuthType::try_from(&router_data.connector_config)?;

        let amt =
            GlobalpaymentsHeartlandAmountConvertor::convert(&router_data.request.capture_money)?;

        Ok(Self {
            header: GlobalpaymentsHeartlandRequestHeader::new(auth.secret_api_key),
            transaction: GlobalpaymentsHeartlandCreditAddToBatch {
                gateway_txn_id: router_data.request.get_connector_transaction_id()?,
                amt,
            },
        })
    }
}

/// `<CreditAddToBatch />` is empty — success is the gateway code alone.
pub type GlobalpaymentsHeartlandCaptureResponse = GlobalpaymentsHeartlandAckEnvelope;

impl TryFrom<ResponseRouterData<GlobalpaymentsHeartlandCaptureResponse, Self>>
    for CaptureRouterData
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<GlobalpaymentsHeartlandCaptureResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let header = item.response.header();

        if !header.is_gateway_accepted() {
            let status = AttemptStatus::CaptureFailed;
            return Ok(Self {
                response: Err(payment_error_response(
                    header,
                    header.error_code(),
                    header.error_message(),
                    item.http_code,
                    status,
                )),
                resource_common_data: PaymentFlowData {
                    status,
                    ..item.router_data.resource_common_data.clone()
                },
                ..item.router_data
            });
        }

        // The capture's own `GatewayTxnId` identifies the *batch* leg, not the payment.
        // PSync must keep querying the original authorization id, so the payment's
        // `connector_transaction_id` is echoed back unchanged and the batch id is exposed
        // as the response reference instead.
        let original_txn_id = item.router_data.request.get_connector_transaction_id().ok();
        let resource_id = match original_txn_id {
            Some(id) => ResponseId::ConnectorTransactionId(id),
            None => ResponseId::NoResponseId,
        };

        Ok(Self {
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id,
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: header.gateway_txn_id.clone(),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::Charged,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}
