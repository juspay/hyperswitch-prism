use super::*;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GivepaymentsPaymentsRequestData<T: PaymentMethodDataTypes> {
    pub(super) amount: MinorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) description: Option<String>,
    pub(super) paymethod: GivepaymentsPaymentDetails<T>,
    pub(super) customer: GivepaymentsCustomerDetails,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) fee_payer: Option<ServiceFeePayer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) external_reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) metadata: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) send_receipt: Option<bool>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GivepaymentsPaymentDetails<T: PaymentMethodDataTypes> {
    #[serde(flatten)]
    pub(super) payment_method: GivepaymentsPaymentMethod<T>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(untagged)]
pub enum GivepaymentsPaymentMethod<T: PaymentMethodDataTypes> {
    Card {
        card: CardDetails<T>,
        #[serde(skip_serializing_if = "Option::is_none")]
        billing_address: Box<Option<GivepaymentsAddressDetails>>,
    },
    CardToken {
        card_token: CardTokenDetails,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CardDetails<T: PaymentMethodDataTypes> {
    pub(super) name: Secret<String>,
    pub(super) number: RawCardNumber<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cvv: Option<Secret<String>>,
    pub(super) exp_year: Secret<i32>,
    pub(super) exp_month: Secret<i8>,
    pub(super) tokenize: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CardTokenDetails {
    pub(super) id: Secret<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GivepaymentsAddressDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<Secret<String>>,
    line1: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line2: Option<Secret<String>>,
    city: Secret<String>,
    state: Secret<String>,
    zip: Secret<String>,
    country: CountryAlpha2,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(super) struct GivepaymentsCustomerDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Secret<String>>,
    email: pii::Email,
    #[serde(skip_serializing_if = "Option::is_none")]
    phone: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    company_name: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shipping_address: Option<GivepaymentsAddressDetails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email_verification_code: Option<Secret<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ServiceFeePayer {
    Customer,
    Merchant,
}

pub(super) trait GetEmail {
    fn get_email(&self) -> Result<pii::Email, error_stack::Report<errors::IntegrationError>>;
}

impl TryFrom<&AddressDetails> for GivepaymentsAddressDetails {
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(address: &AddressDetails) -> Result<Self, Self::Error> {
        Ok(Self {
            id: None,
            name: address.get_optional_full_name(),
            line1: address.get_line1()?.clone(),
            line2: address.get_optional_line2(),
            city: address.get_city()?.clone(),
            state: address.get_state()?.clone(),
            zip: address.get_zip()?.clone(),
            country: *address.get_country()?,
        })
    }
}

fn get_shipping_details<F, Req>(
    item: &RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>,
) -> Result<Option<GivepaymentsAddressDetails>, error_stack::Report<errors::IntegrationError>> {
    item.resource_common_data
        .get_optional_shipping()
        .and_then(|shipping| shipping.address.as_ref())
        .filter(|address| {
            address.line1.is_some()
                && address.city.is_some()
                && address.state.is_some()
                && address.zip.is_some()
                && address.country.is_some()
        })
        .map(GivepaymentsAddressDetails::try_from)
        .transpose()
}

pub(super) fn get_customer_details<F, Req>(
    item: &RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>,
) -> Result<GivepaymentsCustomerDetails, error_stack::Report<errors::IntegrationError>>
where
    Req: GetEmail,
{
    Ok(GivepaymentsCustomerDetails {
        id: None,
        email: item
            .resource_common_data
            .get_billing_email()
            .or_else(|_| item.request.get_email())?,
        phone: item
            .resource_common_data
            .get_optional_billing_phone_number(),
        first_name: item.resource_common_data.get_optional_billing_first_name(),
        last_name: item.resource_common_data.get_optional_billing_last_name(),
        company_name: None,
        shipping_address: get_shipping_details(item)?,
        email_verification_code: None,
    })
}

pub type GivepaymentsPaymentResponseData =
    GivepaymentsResponseData<GivepaymentsPaymentStatus, GivepaymentsPaymentProcessingState>;

pub type GivepaymentsRefundResponseData =
    GivepaymentsResponseData<GivepaymentsRefundStatus, GivepaymentsRefundProcessingState>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GivepaymentsResponseData<S, P> {
    pub id: String,
    pub status: S,
    pub processing_state: P,
    total_amount: MinorUnit,
    net_amount: MinorUnit,
    fee_amount: MinorUnit,
    fees_paid_by: Option<ServiceFeePayer>,
    reversal_status: Option<GivepaymentsReversalStatus>,
    billing_descriptor: Option<String>,
    description: Option<String>,
    pub external_reference: Option<String>,
    metadata: Option<serde_json::Value>,
    #[serde(alias = "cancel_reason")]
    void_reason: Option<String>,
    pub paymethod_token: Option<PayMethodTokenDetails>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GivepaymentsPaymentStatus {
    Pending,
    Failed,
    Voided,
    Successful,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GivepaymentsPaymentProcessingState {
    Created,
    Failed,
    Voided,
    Declined,
    Authorized,
    Captured,
    Settled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GivepaymentsRefundStatus {
    Pending,
    Failed,
    Canceled,
    Successful,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GivepaymentsRefundProcessingState {
    Created,
    Pending,
    Failed,
    Declined,
    Canceled,
    Approved,
    Settled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PayMethodTokenDetails {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum GivepaymentsReversalStatus {
    PartiallyReversed,
    FullyReversed,
    #[serde(other)]
    Unknown,
}

impl From<GivepaymentsPaymentProcessingState> for AttemptStatus {
    fn from(item: GivepaymentsPaymentProcessingState) -> Self {
        match item {
            GivepaymentsPaymentProcessingState::Created
            | GivepaymentsPaymentProcessingState::Authorized => Self::Pending,

            GivepaymentsPaymentProcessingState::Voided => Self::Voided,

            GivepaymentsPaymentProcessingState::Captured
            | GivepaymentsPaymentProcessingState::Settled => Self::Charged,

            GivepaymentsPaymentProcessingState::Failed
            | GivepaymentsPaymentProcessingState::Declined => Self::Failure,
        }
    }
}

impl From<GivepaymentsRefundProcessingState> for RefundStatus {
    fn from(status: GivepaymentsRefundProcessingState) -> Self {
        match status {
            GivepaymentsRefundProcessingState::Created
            | GivepaymentsRefundProcessingState::Pending => Self::Pending,

            GivepaymentsRefundProcessingState::Approved
            | GivepaymentsRefundProcessingState::Settled => Self::Success,

            GivepaymentsRefundProcessingState::Failed
            | GivepaymentsRefundProcessingState::Declined
            | GivepaymentsRefundProcessingState::Canceled => Self::Failure,
        }
    }
}
