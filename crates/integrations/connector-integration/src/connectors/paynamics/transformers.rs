use base64::Engine;
use domain_types::{errors, router_data::ConnectorSpecificConfig};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

const BASIC_AUTH_SCHEME: &str = "Basic";
const EMPTY_FIELD: &str = "";
const NO_ADDITIONAL_AMOUNT: i64 = 0;
const PAYMENT_NOTIFICATION_DISABLED: u8 = 0;
const PAYMENT_NOTIFICATION_EMAIL: u8 = 1;

#[derive(Debug, Clone)]
pub struct PaynamicsAuthType {
    pub merchant_id: Secret<String>,
    pub merchant_key: Secret<String>,
    pub username: Secret<String>,
    pub password: Secret<String>,
}

impl PaynamicsAuthType {
    pub fn generate_authorization_header(&self) -> String {
        let credentials = format!("{}:{}", self.username.peek(), self.password.peek());
        format!(
            "{BASIC_AUTH_SCHEME} {}",
            base64::engine::general_purpose::STANDARD.encode(credentials.as_bytes())
        )
    }
}

impl TryFrom<&ConnectorSpecificConfig> for PaynamicsAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::Paynamics {
                merchant_id,
                merchant_key,
                username,
                password,
                ..
            } => Ok(Self {
                merchant_id: merchant_id.clone(),
                merchant_key: merchant_key.clone(),
                username: username.clone(),
                password: password.clone(),
            }),
            _ => Err(errors::IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    suggested_action: Some("Configure Paynamics merchant_id, merchant_key, username, and password for this connector account.".to_owned()),
                    doc_url: None,
                    additional_context: Some("Expected Paynamics connector configuration but received a different connector configuration.".to_owned()),
                },
            }
            .into()),
        }
    }
}

/// Authentication and transport errors may omit all payment identifiers.
#[derive(Debug, Serialize, Deserialize)]
pub struct PaynamicsErrorResponse {
    pub merchant_id: Option<Secret<String>>,
    pub request_id: Option<String>,
    pub response_id: Option<String>,
    pub response_code: Option<String>,
    pub response_message: Option<String>,
    pub response_advise: Option<String>,
}

use super::PaynamicsRouterData;
use crate::{
    connectors::nexixpay::transformers::NexixpayConnectorMetaData, types::ResponseRouterData,
};
use common_enums::{AttemptStatus, CaptureMethod};
use common_utils::types::{
    AmountConvertor, MinorUnit, Money, StringMajorUnitWithTwoDecimals,
    StringMajorUnitWithTwoDecimalsForConnector,
};
use domain_types::{
    connector_flow::{Authorize, PSync},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData, ResponseId,
    },
    payment_method_data::{BankTransferData, PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::{AuthoriseIntegrityObject, PaymentSynIntegrityObject},
    router_response_types::RedirectForm,
};
use sha2::{Digest, Sha512};
use std::fmt::Debug;

type RequestError = error_stack::Report<errors::IntegrationError>;
fn invalid_data_format(field_name: &'static str) -> RequestError {
    errors::IntegrationError::InvalidDataFormat {
        field_name,
        context: errors::IntegrationErrorContext {
            suggested_action: Some(format!(
                "Correct the format of '{field_name}' and retry the Paynamics request."
            )),
            doc_url: None,
            additional_context: Some(format!(
                "Paynamics request validation failed for '{field_name}'."
            )),
        },
    }
    .into()
}

fn unsupported_payment_method(message: &str) -> RequestError {
    errors::IntegrationError::NotSupported {
        message: message.to_owned(),
        connector: "paynamics",
        context: errors::IntegrationErrorContext {
            suggested_action: Some(
                "Use automatic Authorize or payment Sync with the Landbank channel br_landbank_ph."
                    .to_owned(),
            ),
            doc_url: None,
            additional_context: Some(
                "This Paynamics integration supports Landbank online banking only.".to_owned(),
            ),
        },
    }
    .into()
}

/// Landbank online banking is the only supported payment channel.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Deserialize, strum::AsRefStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum PaynamicsPaymentMethod {
    OnlineBankTransfer,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PaynamicsChannel {
    BrLandbankPh,
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Deserialize, strum::AsRefStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum PaynamicsPaymentAction {
    UrlLink,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, strum::AsRefStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
enum PaynamicsCollectionMethod {
    SinglePay,
}

// These enums represent the supported request values, not provider response statuses.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct PaynamicsMethod {
    pub pmethod: PaynamicsPaymentMethod,
    pub pchannel: PaynamicsChannel,
    pub payment_action: PaynamicsPaymentAction,
}
pub fn payment_method<T: PaymentMethodDataTypes>(
    data: &PaymentMethodData<T>,
) -> Result<PaynamicsMethod, RequestError> {
    let channel = match data {
        PaymentMethodData::BankTransfer(bank) => match bank.as_ref() {
            BankTransferData::LocalBankTransfer { bank_code } => match bank_code.as_deref() {
                Some("br_landbank_ph") => PaynamicsChannel::BrLandbankPh,
                None => {
                    return Err(domain_types::utils::missing_field_err(
                        "bank_transfer.local_bank_transfer.bank_code",
                    )())
                }
                Some(_) => {
                    return Err(invalid_data_format(
                        "bank_transfer.local_bank_transfer.bank_code",
                    ))
                }
            },
            _ => {
                return Err(unsupported_payment_method(
                    "bank transfer variant is not supported",
                ))
            }
        },
        _ => {
            return Err(unsupported_payment_method(
                "payment method is not supported",
            ))
        }
    };
    Ok(PaynamicsMethod {
        pmethod: PaynamicsPaymentMethod::OnlineBankTransfer,
        pchannel: channel,
        payment_action: PaynamicsPaymentAction::UrlLink,
    })
}

/// SHA512 of UTF-8 field concatenation, not HMAC. Never log the preimage.
pub fn sign_fields(fields: &[&str], key: &Secret<String>) -> Secret<String> {
    let mut digest = Sha512::new();
    for field in fields {
        digest.update(field.as_bytes());
    }
    digest.update(key.peek().as_bytes());
    Secret::new(format!("{:x}", digest.finalize()))
}

/// Convert through the shared exact fixed-two-decimal amount converter.
fn convert_amount(
    amount: MinorUnit,
    currency: common_enums::Currency,
) -> Result<StringMajorUnitWithTwoDecimals, RequestError> {
    StringMajorUnitWithTwoDecimalsForConnector
        .convert(&Money::from_minor_unit(amount, currency))
        .and_then(|converted| converted.validate_unsigned("amount"))
        .change_context(errors::IntegrationError::AmountConversionFailed {
            context: errors::IntegrationErrorContext {
                suggested_action: Some("Provide a non-negative amount in minor units and its currency, exactly representable with two decimal places in Paynamics' major-unit format.".to_owned()),
                doc_url: None,
                additional_context: Some("Paynamics requires an unsigned major-unit amount with exactly two decimal places; the shared converter cannot round fractional minor units.".to_owned()),
            },
        })
}

/// Include typed amount bytes directly in the signature without converting via floats.
fn sign_typed_fields(
    fields: &[&dyn common_utils::crypto::SignatureValue],
    key: &Secret<String>,
) -> Secret<String> {
    let mut digest = Sha512::new();
    common_utils::crypto::update_signature(fields, |bytes| digest.update(bytes));
    digest.update(key.peek().as_bytes());
    Secret::new(format!("{:x}", digest.finalize()))
}

/// Preserve valid IDs up to 32 characters; shorten longer IDs deterministically.
pub fn normalize_request_id(value: &str) -> Result<String, RequestError> {
    if value.is_empty() || value.chars().any(|c| c.is_control()) {
        return Err(errors::IntegrationError::InvalidDataFormat {
            field_name: "request_id",
            context: errors::IntegrationErrorContext {
                suggested_action: Some("Provide a non-empty request reference without control characters. References longer than 32 characters are hashed automatically.".to_owned()),
                doc_url: None,
                additional_context: Some("Paynamics request references cannot be empty or contain control characters.".to_owned()),
            },
        }.into());
    }
    if value.chars().count() > 32 {
        let digest = format!("{:x}", Sha512::digest(value.as_bytes()));
        Ok(digest.chars().take(32).collect())
    } else {
        Ok(value.to_owned())
    }
}
/// Workflow sale request with typed sections and masked customer/account values.
#[derive(Debug, Serialize)]
pub struct PaynamicsAuthorizeRequest {
    pub transaction: PaynamicsTransaction,
    pub customer_info: PaynamicsCustomerInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_info: Option<PaynamicsBillingInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_details: Option<PaynamicsOrderDetails>,
}

#[derive(Debug, Serialize)]
pub struct PaynamicsTransaction {
    merchant_id: Secret<String>,
    request_id: String,
    notification_url: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_url: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cancel_url: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pmethod: Option<PaynamicsPaymentMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pchannel: Option<PaynamicsChannel>,
    payment_action: PaynamicsPaymentAction,
    collection_method: PaynamicsCollectionMethod,
    amount: StringMajorUnitWithTwoDecimals,
    currency: common_enums::Currency,
    payment_notification_status: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    payment_notification_channel: Option<u8>,
    signature: Secret<String>,
}

#[derive(Debug, Serialize)]
pub struct PaynamicsCustomerInfo {
    fname: Secret<String>,
    lname: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mname: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phone: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mobile: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dob: Option<Secret<String>>,
    signature: Secret<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct PaynamicsBillingInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    billing_address1: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    billing_address2: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    billing_city: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    billing_zip: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    billing_state: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    billing_country: Option<Secret<String>>,
}

#[derive(Debug, Serialize)]
pub struct PaynamicsOrderDetails {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    orders: Vec<PaynamicsOrderLine>,
    subtotalprice: StringMajorUnitWithTwoDecimals,
    #[serde(skip_serializing_if = "Option::is_none")]
    shippingprice: Option<StringMajorUnitWithTwoDecimals>,
    #[serde(skip_serializing_if = "Option::is_none")]
    discountamount: Option<StringMajorUnitWithTwoDecimals>,
    totalorderamount: StringMajorUnitWithTwoDecimals,
}

#[derive(Debug, Serialize)]
pub struct PaynamicsOrderLine {
    itemname: Secret<String>,
    quantity: String,
    unitprice: StringMajorUnitWithTwoDecimals,
    totalprice: StringMajorUnitWithTwoDecimals,
}

// Landbank sandbox accepts omitted order details and zero shipping/discount fields.
// Supplied item details must still have consistent totals.
fn build_order_details(
    orders: Option<&[domain_types::payment_address::OrderDetailsWithAmount]>,
    shipping_cost: Option<MinorUnit>,
    money: &Money,
) -> Result<Option<PaynamicsOrderDetails>, RequestError> {
    orders
        .filter(|orders| !orders.is_empty())
        .map(|orders| {
            let currency = money.currency();
            let mut lines = Vec::new();
            let mut subtotal = 0i64;
            for order in orders {
                let total = order
                    .amount
                    .get_amount_as_i64()
                    .checked_mul(i64::from(order.quantity))
                    .ok_or_else(|| invalid_data_format("order_details.amount"))?;
                subtotal = subtotal
                    .checked_add(total)
                    .ok_or_else(|| invalid_data_format("order_details.amount"))?;
                lines.push(PaynamicsOrderLine {
                    itemname: Secret::new(order.product_name.clone()),
                    quantity: order.quantity.to_string(),
                    unitprice: convert_amount(order.amount, currency)?,
                    totalprice: convert_amount(MinorUnit::new(total), currency)?,
                });
            }
            let shipping = shipping_cost.unwrap_or(MinorUnit::new(NO_ADDITIONAL_AMOUNT));
            if subtotal.checked_add(shipping.get_amount_as_i64())
                != Some(money.amount().get_amount_as_i64())
            {
                return Err(invalid_data_format("order_details.totalorderamount"));
            }
            Ok(PaynamicsOrderDetails {
                orders: lines,
                subtotalprice: convert_amount(MinorUnit::new(subtotal), currency)?,
                shippingprice: (shipping.get_amount_as_i64() != 0)
                    .then(|| convert_amount(shipping, currency))
                    .transpose()?,
                discountamount: None,
                totalorderamount: convert_amount(money.amount(), currency)?,
            })
        })
        .transpose()
}

fn unsupported_operation(message: &str) -> RequestError {
    errors::IntegrationError::NotSupported {
        message: message.to_owned(),
        connector: "paynamics",
        context: errors::IntegrationErrorContext {
            suggested_action: Some("Use an automatic, on-session, one-time Paynamics sale.".to_owned()),
            doc_url: None,
            additional_context: Some("Manual capture, mandates, and off-session payments are not supported by this Paynamics integration.".to_owned()),
        },
    }
    .into()
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaynamicsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for PaynamicsAuthorizeRequest
{
    type Error = RequestError;
    fn try_from(
        item: PaynamicsRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let data = &item.router_data;
        let req = &data.request;
        let flow = &data.resource_common_data;
        match req.capture_method {
            None | Some(CaptureMethod::Automatic) => Ok(()),
            Some(_) => Err(unsupported_operation(
                "capture_method: only automatic one-time sale is supported",
            )),
        }?;
        match (
            req.mandate_id.is_some(),
            req.setup_mandate_details.is_some(),
            req.off_session,
        ) {
            (false, false, None | Some(false)) => Ok(()),
            _ => Err(unsupported_operation(
                "mandates and off-session payments are not supported",
            )),
        }?;
        let method = payment_method(&req.payment_method_data)?;
        let auth = PaynamicsAuthType::try_from(&data.connector_config)?;
        let id = normalize_request_id(&flow.connector_request_reference_id)?;
        let amount = convert_amount(req.money.amount(), req.money.currency())?;
        let currency = req.money.currency();
        let currency_text = currency.to_string();
        let notify = req
            .webhook_url
            .as_deref()
            .ok_or_else(domain_types::utils::missing_field_err("webhook_url"))?;
        let return_url = req
            .router_return_url
            .as_deref()
            .filter(|url| !url.is_empty())
            .or(flow.return_url.as_deref())
            // Landbank redirects require return and cancel URLs.
            .filter(|url| !url.is_empty())
            .ok_or_else(domain_types::utils::missing_field_err("return_url"))?;
        let fname = req
            .customer
            .as_ref()
            .and_then(|customer| customer.get_first_name().ok())
            .map_or_else(|| flow.get_billing_first_name(), Ok)?;
        let lname = req
            .customer
            .as_ref()
            .and_then(|customer| customer.get_last_name().ok())
            .map_or_else(|| flow.get_billing_last_name(), Ok)?;
        let email = req
            .get_optional_email()
            .map(|email| Secret::new(email.peek().to_owned()));
        // Workflow phone is conditional; retain the unmodified optional number.
        let phone = flow
            .get_optional_billing_phone_number()
            .filter(|number| !number.peek().is_empty());
        let dob = req
            .customer_date_of_birth
            .as_ref()
            .map(|date| Secret::new(date.peek().to_string()));
        let customer_signature = sign_fields(
            &[
                fname.peek(),
                lname.peek(),
                EMPTY_FIELD,
                email
                    .as_ref()
                    .map(|email| email.peek().as_str())
                    .unwrap_or(EMPTY_FIELD),
                phone
                    .as_ref()
                    .map(|number| number.peek().as_str())
                    .unwrap_or(EMPTY_FIELD),
                EMPTY_FIELD,
                dob.as_ref()
                    .map(|date| date.peek().as_str())
                    .unwrap_or(EMPTY_FIELD),
            ],
            &auth.merchant_key,
        );
        let collection_method: PaynamicsCollectionMethod = PaynamicsCollectionMethod::SinglePay;
        let notification_status = PAYMENT_NOTIFICATION_DISABLED.to_string();
        let notification_channel = PAYMENT_NOTIFICATION_EMAIL.to_string();
        let signature = sign_typed_fields(
            &[
                auth.merchant_id.peek(),
                &id,
                &notify,
                &return_url,
                &return_url,
                &method.pmethod.as_ref(),
                &method.payment_action.as_ref(),
                &EMPTY_FIELD,
                &collection_method.as_ref(),
                &EMPTY_FIELD,
                &EMPTY_FIELD,
                &EMPTY_FIELD,
                &amount,
                &currency_text,
                &EMPTY_FIELD,
                &notification_status,
                &notification_channel,
            ],
            &auth.merchant_key,
        );
        let order_details =
            build_order_details(flow.order_details.as_deref(), req.shipping_cost, &req.money)?;
        let billing = Some(PaynamicsBillingInfo {
            billing_address1: flow.get_optional_billing_line1(),
            billing_address2: flow.get_optional_billing_line2(),
            billing_city: flow.get_optional_billing_city(),
            billing_zip: flow.get_optional_billing_zip(),
            billing_state: flow.get_optional_billing_state(),
            billing_country: flow
                .get_optional_billing_country()
                .map(|country| Secret::new(country.to_string())),
        })
        .filter(|billing| {
            billing.billing_address1.is_some()
                || billing.billing_address2.is_some()
                || billing.billing_city.is_some()
                || billing.billing_zip.is_some()
                || billing.billing_state.is_some()
                || billing.billing_country.is_some()
        });
        Ok(Self {
            transaction: PaynamicsTransaction {
                merchant_id: auth.merchant_id,
                request_id: id,
                notification_url: Secret::new(notify.to_owned()),
                response_url: (!return_url.is_empty()).then(|| Secret::new(return_url.to_owned())),
                cancel_url: (!return_url.is_empty()).then(|| Secret::new(return_url.to_owned())),
                pmethod: Some(method.pmethod),
                pchannel: Some(method.pchannel),
                payment_action: method.payment_action,
                collection_method,
                amount: amount.clone(),
                currency,
                payment_notification_status: PAYMENT_NOTIFICATION_DISABLED,
                // Sandbox requires this when notification status is present, including zero.
                payment_notification_channel: Some(PAYMENT_NOTIFICATION_EMAIL),
                signature,
            },
            customer_info: PaynamicsCustomerInfo {
                fname,
                lname,
                mname: None,
                email,
                phone,
                mobile: None,
                dob,
                signature: customer_signature,
            },
            billing_info: billing,
            order_details,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PaynamicsResponseCode {
    /// Transaction approved successfully.
    GR001,
    /// Successful card transaction protected by 3DS; not a Landbank completion.
    GR002,
    /// Transaction pending payment fulfillment or processor completion.
    GR033,
    /// Transaction failed.
    GR003,
    /// Non-card transaction failed with a processor-specific reason.
    GR038,
    /// Transaction failed due to insufficient funds.
    GR039,
    /// Transaction expired before payment.
    GR152,
    /// Transaction cancelled by the merchant.
    GR158,
    /// Requested payment method or channel is not allowed.
    GR150,
    /// Transaction was not found; a query error does not establish payment failure.
    GR122,
    /// Query cannot complete yet; retry with a fresh query reference.
    GR178,
    /// Request ID was already processed.
    GR011,
    /// Merchant ID is incorrect or unregistered.
    GR007,
    /// Merchant key or certificate is invalid.
    GR031,
    /// Request signature verification failed.
    GR036,
    /// Authentication token or credentials are invalid.
    GR153,
    /// Required request fields are missing.
    FR030,
    /// Request fields contain invalid formats or values.
    FR032,
    /// Request parameter values violate required logical conditions.
    FR033,
    /// Request payload format is invalid.
    FR036,
    /// Query executed successfully; inspect the returned transaction status.
    QM001,
    #[serde(other)]
    Unknown,
}
impl From<PaynamicsResponseCode> for AttemptStatus {
    fn from(code: PaynamicsResponseCode) -> Self {
        match code {
            PaynamicsResponseCode::GR001 => Self::Charged,
            PaynamicsResponseCode::GR033
            | PaynamicsResponseCode::GR002
            | PaynamicsResponseCode::QM001
            | PaynamicsResponseCode::Unknown
            | PaynamicsResponseCode::GR122
            | PaynamicsResponseCode::GR178
            | PaynamicsResponseCode::GR011 => Self::Pending,
            PaynamicsResponseCode::GR158 => Self::Voided,
            PaynamicsResponseCode::GR003
            | PaynamicsResponseCode::GR038
            | PaynamicsResponseCode::GR039
            | PaynamicsResponseCode::GR152
            | PaynamicsResponseCode::GR150
            | PaynamicsResponseCode::GR007
            | PaynamicsResponseCode::GR031
            | PaynamicsResponseCode::GR036
            | PaynamicsResponseCode::GR153
            | PaynamicsResponseCode::FR030
            | PaynamicsResponseCode::FR032
            | PaynamicsResponseCode::FR033
            | PaynamicsResponseCode::FR036 => Self::Failure,
        }
    }
}

/// Flat Workflow response, with optional fields left absent for signing. Never
/// insert the outbound request_id into a received signature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaynamicsPaymentResponse {
    pub merchant_id: Option<Secret<String>>,
    pub request_id: Option<String>,
    pub response_id: Option<String>,
    pub gateway_id: Option<String>,
    pub gatewayid: Option<String>,
    pub response_code: String,
    pub response_message: Option<String>,
    pub response_advise: Option<String>,
    pub timestamp: Option<String>,
    pub processor_response_id: Option<String>,
    pub processor_response_authcode: Option<Secret<String>>,
    pub pay_reference: Option<Secret<String>>,
    pub payment_action_info: Option<Secret<String>>,
    pub expiry_limit: Option<String>,
    pub signature: Option<Secret<String>>,
}
impl PaynamicsPaymentResponse {
    pub fn code(&self) -> PaynamicsResponseCode {
        PaynamicsResponseCode::deserialize(serde::de::value::StrDeserializer::<
            serde::de::value::Error,
        >::new(&self.response_code))
        // Appendix B is extensible: unknown business codes remain explicit
        // connector errors, never payment success or terminal failure.
        .unwrap_or(PaynamicsResponseCode::Unknown)
    }
    pub fn is_payment_record(&self) -> bool {
        matches!(
            self.code(),
            PaynamicsResponseCode::GR001
                | PaynamicsResponseCode::GR033
                | PaynamicsResponseCode::GR003
                | PaynamicsResponseCode::GR038
                | PaynamicsResponseCode::GR039
                | PaynamicsResponseCode::GR152
                | PaynamicsResponseCode::GR158
        )
    }
    pub fn verify_signature(
        &self,
        auth: &PaynamicsAuthType,
    ) -> Result<(), error_stack::Report<errors::ConnectorError>> {
        let fail = || {
            crate::utils::response_handling_fail(
                200,
                "paynamics: response identity or signature mismatch",
            )
        };
        if self
            .merchant_id
            .as_ref()
            .is_some_and(|mid| mid.peek() != auth.merchant_id.peek())
        {
            return Err(fail().into());
        }
        if let (Some(a), Some(b)) = (&self.gateway_id, &self.gatewayid) {
            if a != b {
                return Err(fail().into());
            }
        }
        if let Some(received) = &self.signature {
            let expected = sign_fields(
                &[
                    self.merchant_id
                        .as_ref()
                        .map(|s| s.peek().as_str())
                        .unwrap_or(EMPTY_FIELD),
                    self.request_id.as_deref().unwrap_or(EMPTY_FIELD),
                    self.response_id.as_deref().unwrap_or(EMPTY_FIELD),
                    self.gateway_id
                        .as_deref()
                        .or(self.gatewayid.as_deref())
                        .unwrap_or(EMPTY_FIELD),
                    &self.response_code,
                    self.response_message.as_deref().unwrap_or(EMPTY_FIELD),
                    self.response_advise.as_deref().unwrap_or(EMPTY_FIELD),
                    self.timestamp.as_deref().unwrap_or(EMPTY_FIELD),
                    self.processor_response_id.as_deref().unwrap_or(EMPTY_FIELD),
                    self.processor_response_authcode
                        .as_ref()
                        .map(|s| s.peek().as_str())
                        .unwrap_or(EMPTY_FIELD),
                    self.pay_reference
                        .as_ref()
                        .map(|s| s.peek().as_str())
                        .unwrap_or(EMPTY_FIELD),
                ],
                &auth.merchant_key,
            );
            // Fixed 128-byte SHA512 hex; fold all bytes without an early comparison exit.
            let provided = received.peek().as_bytes();
            let wanted = expected.peek().as_bytes();
            let mismatch = provided.len() != wanted.len()
                || provided
                    .iter()
                    .zip(wanted)
                    .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                    != 0;
            if mismatch {
                return Err(fail().into());
            }
        }
        Ok(())
    }
    pub fn redirect(&self) -> Option<Box<RedirectForm>> {
        let text = self.payment_action_info.as_ref()?.peek();
        Some(Box::new(RedirectForm::Form {
            endpoint: text.to_owned(),
            method: common_utils::Method::Get,
            form_fields: Default::default(),
        }))
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        ResponseRouterData<
            PaynamicsPaymentResponse,
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
        >,
    > for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<
            PaynamicsPaymentResponse,
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
        >,
    ) -> Result<Self, Self::Error> {
        let mut data = item.router_data;
        let response = item.response;
        data.resource_common_data.connector_feature_data = None;
        let fail = || {
            crate::utils::response_handling_fail(
                200,
                "paynamics: invalid response or request context",
            )
        };
        let auth = PaynamicsAuthType::try_from(&data.connector_config).map_err(|_| fail())?;
        response.verify_signature(&auth)?;
        data.resource_common_data.raw_connector_status =
            Some(domain_types::connector_types::RawConnectorStatus {
                code: Some(response.response_code.clone()),
                message: response.response_message.clone(),
                reason: response.response_advise.clone(),
            });
        // Appendix B GR011 means the original request was already processed,
        // not that its payment failed. As with query errors, non-payment codes
        // must preserve the caller's state and be reconciled using the original
        // sale reference; never initiate a fresh sale implicitly.
        if !response.is_payment_record() {
            data.response = Err(ErrorResponse {
                status_code: item.http_code,
                code: response.response_code,
                message: response
                    .response_message
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.into()),
                reason: response.response_advise,
                ..Default::default()
            });
            return Ok(data);
        }
        let status = AttemptStatus::from(response.code());
        data.resource_common_data.status = status;
        // Workflow §10.2 ordinary sale response has no comparable amount/currency.
        // The fullwiki amount at line 5265 belongs to static-reference enrollment.
        data.request.integrity_object = Some(AuthoriseIntegrityObject {
            amount: data.request.money.amount(),
            currency: data.request.money.currency(),
        });
        if domain_types::utils::is_payment_failure(status) || status == AttemptStatus::Voided {
            data.response = Err(ErrorResponse {
                status_code: item.http_code,
                code: response.response_code,
                message: response
                    .response_message
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.into()),
                reason: response.response_advise,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: response.response_id,
                ..Default::default()
            });
            return Ok(data);
        }
        data.response = Ok(PaymentsResponseData::TransactionResponse {
            resource_id: response
                .response_id
                .clone()
                .map(ResponseId::ConnectorTransactionId)
                // Workflow §10.2 optional parser IDs: preserve absence rather
                // than substitute the merchant sale reference as a provider ID.
                .unwrap_or(ResponseId::NoResponseId),
            redirection_data: response.redirect(),
            connector_metadata: None,
            mandate_reference: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: None,
            incremental_authorization_allowed: None,
            splits: None,
            status_code: item.http_code,
            payment_account_reference: None,
        });
        Ok(data)
    }
}

#[derive(Debug, Serialize)]
pub struct PaynamicsSyncRequest {
    pub merchant_id: Secret<String>,
    pub request_id: String,
    pub org_trxid2: String,
    pub signature: Secret<String>,
}
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        PaynamicsRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for PaynamicsSyncRequest
{
    type Error = RequestError;
    fn try_from(
        item: PaynamicsRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let data = &item.router_data;
        let auth = PaynamicsAuthType::try_from(&data.connector_config)?;
        let original_id =
            normalize_request_id(&data.resource_common_data.connector_request_reference_id)?;
        let request_id =
            normalize_request_id(&data.resource_common_data.get_merchant_request_id()?)?;
        let signature = sign_fields(
            &[auth.merchant_id.peek(), &request_id, &original_id],
            &auth.merchant_key,
        );
        Ok(Self {
            merchant_id: auth.merchant_id,
            request_id,
            org_trxid2: original_id,
            signature,
        })
    }
}
impl
    TryFrom<
        ResponseRouterData<
            PaynamicsPaymentResponse,
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        >,
    > for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<
            PaynamicsPaymentResponse,
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        >,
    ) -> Result<Self, Self::Error> {
        let mut data = item.router_data;
        let response = item.response;
        let fail = || {
            crate::utils::response_handling_fail(
                item.http_code,
                "paynamics: invalid sync response or sale context",
            )
        };
        let auth = PaynamicsAuthType::try_from(&data.connector_config).map_err(|_| fail())?;
        response.verify_signature(&auth)?;
        data.resource_common_data.raw_connector_status =
            Some(domain_types::connector_types::RawConnectorStatus {
                code: Some(response.response_code.clone()),
                message: response.response_message.clone(),
                reason: response.response_advise.clone(),
            });
        // Query errors can echo the CURRENT query ID (observed GR122), not the
        // sale ID. They do not establish the payment's state or provider ID.
        if !response.is_payment_record() {
            data.response = Err(ErrorResponse {
                status_code: item.http_code,
                code: response.response_code,
                message: response
                    .response_message
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.into()),
                reason: response.response_advise,
                ..Default::default()
            });
            return Ok(data);
        }
        // §10.9 returns the Workflow record; provider IDs may change between phases.
        let status = AttemptStatus::from(response.code());
        data.resource_common_data.status = status;
        // Ordinary Workflow records omit amount/currency (§10.2/§10.9).
        // Use the dedicated Sync money fields; do not retain duplicate amounts in the carrier.
        data.request.integrity_object = Some(PaymentSynIntegrityObject {
            amount: data.request.money.amount(),
            currency: data.request.money.currency(),
        });
        let provider_id = response
            .response_id
            .clone()
            .filter(|id| !id.is_empty())
            .or_else(|| match &data.request.connector_transaction_id {
                ResponseId::ConnectorTransactionId(id) if !id.is_empty() => Some(id.clone()),
                _ => None,
            });
        if domain_types::utils::is_payment_failure(status) || status == AttemptStatus::Voided {
            data.response = Err(ErrorResponse {
                status_code: item.http_code,
                code: response.response_code,
                message: response
                    .response_message
                    .unwrap_or_else(|| common_utils::consts::NO_ERROR_MESSAGE.into()),
                reason: response.response_advise,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: provider_id,
                ..Default::default()
            });
            return Ok(data);
        }
        data.response = Ok(PaymentsResponseData::TransactionResponse {
            resource_id: provider_id
                .clone()
                .map(ResponseId::ConnectorTransactionId)
                // Workflow §10.9 uses optional provider IDs across phases;
                // retain the caller's existing ID if no provider ID was returned.
                .unwrap_or_else(|| data.request.connector_transaction_id.clone()),
            redirection_data: response.redirect(),
            connector_metadata: None,
            mandate_reference: None,
            network_txn_id: None,
            network_txn_link_id: None,
            connector_response_reference_id: provider_id,
            incremental_authorization_allowed: None,
            splits: None,
            status_code: item.http_code,
            payment_account_reference: None,
        });
        Ok(data)
    }
}

/// Workflow query returns the same flat response contract (§10.9).
pub type PaynamicsSyncResponse = PaynamicsPaymentResponse;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
