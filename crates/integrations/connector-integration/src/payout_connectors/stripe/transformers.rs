//! Stripe Connect payout transformers.

use std::fmt::Debug;

use common_utils::types::{MinorUnit, MinorUnitInConnectorDecimals, Money};
use domain_types::{
    connector_flow::{
        PayoutCreate, PayoutCreateRecipient, PayoutEnrollDisburseAccount, PayoutGet,
        PayoutTransfer, PayoutVoid,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::PaymentMethodDataTypes,
    payouts::payout_method_data::{Bank, PayoutMethodData},
    payouts::payouts_types::{
        PayoutAccountType, PayoutCreateRecipientRequest, PayoutCreateRecipientResponse,
        PayoutCreateRequest, PayoutCreateResponse, PayoutEnrollDisburseAccountRequest,
        PayoutEnrollDisburseAccountResponse, PayoutFlowData, PayoutGetRequest, PayoutGetResponse,
        PayoutTransferRequest, PayoutTransferResponse, PayoutVoidRequest, PayoutVoidResponse,
    },
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use error_stack::report;
use hyperswitch_masking::Secret;
use serde::{Deserialize, Serialize};

use crate::{connectors::stripe::transformers::StripeCurrencyDecimals, types::ResponseRouterData};

/// Converts payout amounts between core and Stripe, which takes whole units only for HUF and TWD
const STRIPE_PAYOUT_AMOUNT_CONVERTOR: MinorUnitInConnectorDecimals<StripeCurrencyDecimals> =
    MinorUnitInConnectorDecimals::new(StripeCurrencyDecimals::Payouts);

fn payout_amount_to_stripe(
    money: &Money,
) -> Result<MinorUnit, error_stack::Report<IntegrationError>> {
    domain_types::utils::convert_amount(&STRIPE_PAYOUT_AMOUNT_CONVERTOR, money)
}

// =============================================================================
// AUTH
// =============================================================================

pub struct StripeAuthType {
    pub api_key: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for StripeAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(item: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match item {
            ConnectorSpecificConfig::Stripe { api_key, .. } => Ok(Self {
                api_key: api_key.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Stripe payouts requires a Stripe connector auth type".to_string(),
                    ),
                    suggested_action: Some(
                        "Configure the merchant connector account with Stripe credentials"
                            .to_string(),
                    ),
                    doc_url: None,
                },
            }
            .into()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StripeConnectPayoutStatus {
    Canceled,
    Failed,
    InTransit,
    Paid,
    Pending,
    /// Any status Stripe adds later. Mapped to `Pending` so the flow keeps
    /// polling instead of failing deserialization.
    #[serde(other)]
    Unknown,
}

impl From<StripeConnectPayoutStatus> for common_enums::PayoutStatus {
    fn from(status: StripeConnectPayoutStatus) -> Self {
        match status {
            StripeConnectPayoutStatus::Paid => Self::Success,
            StripeConnectPayoutStatus::Pending => Self::Pending,
            StripeConnectPayoutStatus::InTransit => Self::Pending,
            StripeConnectPayoutStatus::Failed => Self::Failure,
            StripeConnectPayoutStatus::Canceled => Self::Cancelled,
            StripeConnectPayoutStatus::Unknown => Self::Pending,
        }
    }
}

const STRIPE_ACCOUNT_TYPE_INDIVIDUAL: &str = "individual";
const STRIPE_ACCOUNT_TYPE_COMPANY: &str = "company";
const STRIPE_EXTERNAL_ACCOUNT_OBJECT_BANK: &str = "bank_account";

// =============================================================================
// PAYOUT CREATE (TRANSFER CREATE)
// =============================================================================

#[derive(Clone, Debug, Serialize)]
pub struct StripeConnectPayoutCreateRequest {
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
    pub destination: String,
    pub transfer_group: Option<String>,
}

fn validate_payout_currency(
    money: &Money,
    destination_currency: common_enums::Currency,
) -> Result<(), error_stack::Report<IntegrationError>> {
    if money.currency() == destination_currency {
        Ok(())
    } else {
        Err(report!(IntegrationError::InvalidDataFormat {
            field_name: "destination_currency",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Stripe transfer amount currency must match destination_currency; this API does not perform currency conversion"
                        .to_string(),
                ),
                suggested_action: Some(
                    "Provide the transfer amount in destination_currency before calling the connector"
                        .to_string(),
                ),
                doc_url: Some("https://docs.stripe.com/api/transfers/create".to_string()),
            },
        }))
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutCreate,
                PayoutFlowData,
                PayoutCreateRequest<T>,
                PayoutCreateResponse,
            >,
            T,
        >,
    > for StripeConnectPayoutCreateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutCreate,
                PayoutFlowData,
                PayoutCreateRequest<T>,
                PayoutCreateResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        validate_payout_currency(&request.money, request.destination_currency)?;
        let amount = payout_amount_to_stripe(&request.money)?;
        let currency = request.money.currency();

        let destination = request
            .customer
            .as_ref()
            .and_then(|c| c.connector_customer_id.clone())
            .ok_or_else(|| {
                report!(IntegrationError::MissingRequiredField {
                    field_name: "customer.connector_customer_id",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Stripe transfers are created against the connected account, so the \
                             `acct_…` id is required as the transfer destination"
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Run PayoutCreateRecipient first so the connected account id is available"
                                .to_string(),
                        ),
                        doc_url: None,
                    },
                })
            })?;

        let transfer_group = Some(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
        );

        Ok(Self {
            amount,
            currency,
            destination,
            transfer_group,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectPayoutCreateResponse {
    pub id: String,
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<ResponseRouterData<StripeConnectPayoutCreateResponse, Self>>
    for RouterDataV2<PayoutCreate, PayoutFlowData, PayoutCreateRequest<T>, PayoutCreateResponse>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StripeConnectPayoutCreateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PayoutCreateResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                // A Stripe Transfer object carries no status. Only the payout created by
                // the follow-up transfer call has one, so this stage is not yet fulfilled.
                payout_status: common_enums::PayoutStatus::RequiresFulfillment,
                connector_payout_id: Some(item.response.id.clone()),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// PAYOUT FULFILL (PAYOUT CREATE)
// =============================================================================

#[derive(Clone, Debug, Serialize)]
pub struct StripeConnectPayoutFulfillRequest {
    pub amount: MinorUnit,
    pub currency: common_enums::Currency,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
            T,
        >,
    > for StripeConnectPayoutFulfillRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutTransfer,
                PayoutFlowData,
                PayoutTransferRequest<T>,
                PayoutTransferResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        validate_payout_currency(&request.money, request.destination_currency)?;
        let amount = payout_amount_to_stripe(&request.money)?;
        let currency = request.money.currency();
        Ok(Self { amount, currency })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectPayoutFulfillResponse {
    pub id: String,
    pub status: StripeConnectPayoutStatus,
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<ResponseRouterData<StripeConnectPayoutFulfillResponse, Self>>
    for RouterDataV2<
        PayoutTransfer,
        PayoutFlowData,
        PayoutTransferRequest<T>,
        PayoutTransferResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StripeConnectPayoutFulfillResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PayoutTransferResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status: item.response.status.into(),
                connector_payout_id: Some(item.response.id.clone()),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// PAYOUT VOID (TRANSFER REVERSAL)
// =============================================================================

// Stripe reverses the full remaining transfer when no amount is supplied. The void
// request carries no amount, so there is nothing to send in the request body.
#[derive(Clone, Debug, Serialize)]
pub struct StripeConnectReversalRequest;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectReversalResponse {
    pub id: String,
    pub source_refund: Option<String>,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::StripePayoutsRouterData<
            RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>,
            T,
        >,
    > for StripeConnectReversalRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        _item: super::StripePayoutsRouterData<
            RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self)
    }
}

impl TryFrom<ResponseRouterData<StripeConnectReversalResponse, Self>>
    for RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StripeConnectReversalResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PayoutVoidResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                // Stripe reverses the transfer synchronously, so a successful
                // reversal response is the final state. Report it as cancelled
                // instead of leaving the payout pending forever.
                payout_status: common_enums::PayoutStatus::Cancelled,
                connector_payout_id: item.router_data.request.connector_payout_id.clone(),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// PAYOUT GET (PAYOUT RETRIEVE)
// =============================================================================

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectPayoutRetrieveResponse {
    pub id: String,
    pub status: StripeConnectPayoutStatus,
}

impl TryFrom<ResponseRouterData<StripeConnectPayoutRetrieveResponse, Self>>
    for RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StripeConnectPayoutRetrieveResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PayoutGetResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status: item.response.status.into(),
                connector_payout_id: Some(item.response.id.clone()),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// RECIPIENT CREATE (CONNECTED ACCOUNT)
// =============================================================================

#[derive(Clone, Debug, Serialize)]
pub struct StripeConnectRecipientCreateRequest {
    #[serde(rename = "type")]
    pub account_type: String,
    pub country: Option<common_enums::CountryAlpha2>,
    pub email: Option<common_utils::pii::Email>,

    #[serde(rename = "capabilities[card_payments][requested]")]
    pub capabilities_card_payments: Option<bool>,

    #[serde(rename = "capabilities[transfers][requested]")]
    pub capabilities_transfers: Option<bool>,

    #[serde(rename = "tos_acceptance[date]")]
    pub tos_acceptance_date: Option<i64>,

    #[serde(rename = "tos_acceptance[ip]")]
    pub tos_acceptance_ip: Option<Secret<String>>,
    pub business_type: String,

    #[serde(rename = "business_profile[mcc]")]
    pub business_profile_mcc: Option<i32>,

    #[serde(rename = "business_profile[url]")]
    pub business_profile_url: Option<Secret<String>>,

    #[serde(rename = "business_profile[name]")]
    pub business_profile_name: Option<Secret<String>>,

    #[serde(rename = "company[name]")]
    pub company_name: Option<Secret<String>>,

    #[serde(rename = "company[address][line1]")]
    pub company_address_line1: Option<Secret<String>>,

    #[serde(rename = "company[address][line2]")]
    pub company_address_line2: Option<Secret<String>>,

    #[serde(rename = "company[address][postal_code]")]
    pub company_address_postal_code: Option<Secret<String>>,

    #[serde(rename = "company[address][city]")]
    pub company_address_city: Option<Secret<String>>,

    #[serde(rename = "company[address][state]")]
    pub company_address_state: Option<Secret<String>>,

    #[serde(rename = "company[phone]")]
    pub company_phone: Option<Secret<String>>,

    #[serde(rename = "company[tax_id]")]
    pub company_tax_id: Option<Secret<String>>,

    #[serde(rename = "company[owners_provided]")]
    pub company_owners_provided: Option<bool>,

    #[serde(rename = "individual[first_name]")]
    pub individual_first_name: Option<Secret<String>>,

    #[serde(rename = "individual[last_name]")]
    pub individual_last_name: Option<Secret<String>>,

    #[serde(rename = "individual[dob][day]")]
    pub individual_dob_day: Option<Secret<String>>,

    #[serde(rename = "individual[dob][month]")]
    pub individual_dob_month: Option<Secret<String>>,

    #[serde(rename = "individual[dob][year]")]
    pub individual_dob_year: Option<Secret<String>>,

    #[serde(rename = "individual[address][line1]")]
    pub individual_address_line1: Option<Secret<String>>,

    #[serde(rename = "individual[address][line2]")]
    pub individual_address_line2: Option<Secret<String>>,

    #[serde(rename = "individual[address][postal_code]")]
    pub individual_address_postal_code: Option<Secret<String>>,

    #[serde(rename = "individual[address][city]")]
    pub individual_address_city: Option<Secret<String>>,

    #[serde(rename = "individual[address][state]")]
    pub individual_address_state: Option<Secret<String>>,

    #[serde(rename = "individual[email]")]
    pub individual_email: Option<common_utils::pii::Email>,

    #[serde(rename = "individual[phone]")]
    pub individual_phone: Option<Secret<String>>,

    #[serde(rename = "individual[id_number]")]
    pub individual_id_number: Option<Secret<String>>,

    #[serde(rename = "individual[ssn_last_4]")]
    pub individual_ssn_last_4: Option<Secret<String>>,

    #[serde(rename = "settings[payments][statement_descriptor]")]
    pub statement_descriptor: Option<Secret<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectRecipientCreateResponse {
    pub id: String,
}

// =============================================================================
// RECIPIENT ACCOUNT CREATE (EXTERNAL ACCOUNT)
// =============================================================================

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum StripeConnectRecipientAccountCreateRequest {
    Bank(RecipientBankAccountRequest),
}

#[derive(Clone, Debug, Serialize)]
pub struct RecipientBankAccountRequest {
    #[serde(rename = "external_account[object]")]
    pub external_account_object: String,

    #[serde(rename = "external_account[country]")]
    pub external_account_country: common_enums::CountryAlpha2,

    #[serde(rename = "external_account[currency]")]
    pub external_account_currency: common_enums::Currency,

    #[serde(rename = "external_account[account_holder_name]")]
    pub external_account_account_holder_name: Secret<String>,

    #[serde(rename = "external_account[account_holder_type]")]
    pub external_account_account_holder_type: String,

    #[serde(rename = "external_account[account_number]")]
    pub external_account_account_number: Secret<String>,

    #[serde(rename = "external_account[routing_number]")]
    pub external_account_routing_number: Secret<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectRecipientAccountCreateResponse {
    pub id: String,
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutCreateRecipient,
                PayoutFlowData,
                PayoutCreateRecipientRequest<T>,
                PayoutCreateRecipientResponse,
            >,
            T,
        >,
    > for StripeConnectRecipientCreateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutCreateRecipient,
                PayoutFlowData,
                PayoutCreateRecipientRequest<T>,
                PayoutCreateRecipientResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;

        // OSS takes the business type from the vendor details. Fall back to the
        // recipient type so callers that only send `recipient_type` keep working.
        // The wire value comes from the same match so the `company[…]` group
        // cannot contradict `vendor_type`.
        let (is_company, business_type) = match request.get_vendor_type() {
            Some(common_enums::BankHolderType::Business) => {
                (true, STRIPE_ACCOUNT_TYPE_COMPANY.to_string())
            }
            Some(common_enums::BankHolderType::Personal) => {
                (false, STRIPE_ACCOUNT_TYPE_INDIVIDUAL.to_string())
            }
            None => {
                // `is_company` is a bool, so an if/else is used here; clippy's
                // match_bool lint is denied in CI.
                let is_company = request.is_company();
                let business_type = if is_company {
                    STRIPE_ACCOUNT_TYPE_COMPANY
                } else {
                    STRIPE_ACCOUNT_TYPE_INDIVIDUAL
                }
                .to_string();
                (is_company, business_type)
            }
        };

        let account_type = match request.get_account_type() {
            Some(PayoutAccountType::Custom) => "custom",
            Some(PayoutAccountType::Express) => "express",
            Some(PayoutAccountType::Standard) => "standard",
            None => {
                return Err(report!(IntegrationError::MissingRequiredField {
                    field_name: "account_type",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Stripe requires the account type (custom, express or standard)"
                                .to_string(),
                        ),
                        suggested_action: Some("Send account_type in vendor_details".to_string()),
                        doc_url: None,
                    },
                }));
            }
        }
        .to_string();
        let phone = request.get_phone();

        // Name and date of birth describe a natural person, so they are only sent on
        // `individual[…]`. They are sent when the caller provides them; requiring them
        // for a company makes a company recipient impossible to create.
        let (first_name, last_name, dob_day, dob_month, dob_year) = if is_company {
            (None, None, None, None, None)
        } else {
            let (day, month, year) = match request.get_date_of_birth_parts()? {
                Some((day, month, year)) => (Some(day), Some(month), Some(year)),
                None => (None, None, None),
            };
            (
                request.get_first_name(),
                request.get_last_name(),
                day,
                month,
                year,
            )
        };

        let business_profile_mcc = request.get_vendor_category_code_i32()?;
        let business_profile_url = request.get_vendor_url();
        let business_profile_name = request.get_vendor_name();
        let statement_descriptor = request.get_statement_descriptor();
        let tos_acceptance_ip = request.get_tos_acceptance_ip();
        let (id_number, ssn_last_4) = request.get_id_number_or_ssn_last_4();

        let email = request.get_email_from_customer_or_billing();
        let billing = request.get_optional_billing_address();
        let addr_line1 = billing.and_then(|addr| addr.get_optional_line1());
        let addr_line2 = billing.and_then(|addr| addr.get_optional_line2());
        let addr_zip = billing.and_then(|addr| addr.get_optional_zip());
        let addr_city = billing.and_then(|addr| addr.get_optional_city());
        let addr_state = billing.and_then(|addr| addr.get_optional_state());
        let addr_country = billing
            .and_then(|addr| addr.get_optional_country())
            .ok_or_else(|| {
                report!(IntegrationError::MissingRequiredField {
                    field_name: "billing.address.country",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Billing country is required to create a Stripe connected account"
                                .to_string(),
                        ),
                        suggested_action: Some(
                            "Provide the recipient's billing address country".to_string(),
                        ),
                        doc_url: None,
                    },
                })
            })?;

        Ok(Self {
            account_type,
            country: Some(addr_country),
            email: email.clone(),
            capabilities_card_payments: request.get_card_payments_enabled(),
            capabilities_transfers: request.get_transfers_enabled(),
            tos_acceptance_date: request.get_tos_acceptance_date(),
            tos_acceptance_ip,
            business_type,
            business_profile_mcc,
            business_profile_url,
            business_profile_name: business_profile_name.clone(),

            company_name: if is_company {
                business_profile_name
            } else {
                None
            },
            company_address_line1: addr_line1.clone().filter(|_| is_company),
            company_address_line2: addr_line2.clone().filter(|_| is_company),
            company_address_postal_code: addr_zip.clone().filter(|_| is_company),
            company_address_city: addr_city.clone().filter(|_| is_company),
            company_address_state: addr_state.clone().filter(|_| is_company),
            company_phone: if is_company { phone.clone() } else { None },
            company_tax_id: id_number.clone().filter(|_| is_company),
            company_owners_provided: request.get_owners_provided(),

            individual_first_name: first_name,
            individual_last_name: last_name,
            individual_dob_day: dob_day,
            individual_dob_month: dob_month,
            individual_dob_year: dob_year,
            individual_address_line1: addr_line1.filter(|_| !is_company),
            individual_address_line2: addr_line2.filter(|_| !is_company),
            individual_address_postal_code: addr_zip.filter(|_| !is_company),
            individual_address_city: addr_city.filter(|_| !is_company),
            individual_address_state: addr_state.filter(|_| !is_company),
            // Stripe rejects any `individual[…]` parameter on a company account, so the
            // email only rides on `individual[email]` for an individual account. The
            // top-level `email` above carries it either way.
            individual_email: email.filter(|_| !is_company),
            individual_phone: if is_company { None } else { phone },
            individual_id_number: id_number.filter(|_| !is_company),
            individual_ssn_last_4: ssn_last_4.filter(|_| !is_company),

            statement_descriptor,
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<ResponseRouterData<StripeConnectRecipientCreateResponse, Self>>
    for RouterDataV2<
        PayoutCreateRecipient,
        PayoutFlowData,
        PayoutCreateRecipientRequest<T>,
        PayoutCreateRecipientResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StripeConnectRecipientCreateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PayoutCreateRecipientResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status: common_enums::PayoutStatus::RequiresVendorAccountCreation,
                connector_payout_id: Some(item.response.id.clone()),
                status_code: item.http_code,
                // The connected-account id is returned in connector_payout_id; later
                // flows send it back as customer.connector_customer_id, so no connector
                // metadata needs threading here.
                payout_connector_metadata: None,
            }),
            ..item.router_data
        })
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutEnrollDisburseAccount,
                PayoutFlowData,
                PayoutEnrollDisburseAccountRequest<T>,
                PayoutEnrollDisburseAccountResponse,
            >,
            T,
        >,
    > for StripeConnectRecipientAccountCreateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: super::StripePayoutsRouterData<
            RouterDataV2<
                PayoutEnrollDisburseAccount,
                PayoutFlowData,
                PayoutEnrollDisburseAccountRequest<T>,
                PayoutEnrollDisburseAccountResponse,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let request = &router_data.request;
        let payout_method_data = request.get_payout_method_data()?;

        match payout_method_data {
            // Card payouts need real tokenization; Stripe's test debit token would
            // enrol a fake card, so reject cards until that is wired.
            PayoutMethodData::Card(_) => Err(unsupported_enroll_rail("card")),
            PayoutMethodData::Bank(Bank::Ach(ach)) => {
                let country = ach.bank_country_code.ok_or_else(|| {
                    report!(IntegrationError::MissingRequiredField {
                        field_name: "bank_country_code",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Bank country code is required to create a Stripe external bank account"
                                    .to_string(),
                            ),
                            suggested_action: Some(
                                "Provide the bank account country code".to_string(),
                            ),
                            doc_url: None,
                        },
                    })
                })?;
                // The external account is denominated in the payout currency; fall
                // back to the amount currency when the caller omits it.
                let currency = request
                    .destination_currency
                    .unwrap_or(request.source_currency);
                let account_holder_name = request.get_customer_name().ok_or_else(|| {
                    report!(IntegrationError::MissingRequiredField {
                        field_name: "customer.name",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Account holder name is required to create a Stripe external bank account"
                                    .to_string(),
                            ),
                            suggested_action: Some("Provide the customer name".to_string()),
                            doc_url: None,
                        },
                    })
                })?;

                Ok(Self::Bank(RecipientBankAccountRequest {
                    external_account_object: STRIPE_EXTERNAL_ACCOUNT_OBJECT_BANK.to_string(),
                    external_account_country: country,
                    external_account_currency: currency,
                    external_account_account_holder_name: account_holder_name,
                    external_account_account_holder_type: match request
                        .get_external_account_account_holder_type()?
                    {
                        common_enums::BankHolderType::Personal => "individual",
                        common_enums::BankHolderType::Business => "company",
                    }
                    .to_string(),
                    external_account_account_number: ach.bank_account_number.clone(),
                    external_account_routing_number: ach.bank_routing_number.clone(),
                }))
            }
            PayoutMethodData::Bank(Bank::Bacs(_)) => Err(unsupported_enroll_rail("Bacs")),
            PayoutMethodData::Bank(Bank::Sepa(_)) => Err(unsupported_enroll_rail("SEPA")),
            PayoutMethodData::Bank(Bank::Ted(_)) => Err(unsupported_enroll_rail("TED")),
            PayoutMethodData::Bank(Bank::Pix(_)) => Err(unsupported_enroll_rail("Pix")),
            PayoutMethodData::Bank(Bank::Tes(_)) => Err(unsupported_enroll_rail("Tes")),
            PayoutMethodData::Bank(Bank::PixKey(_)) => Err(unsupported_enroll_rail("Pix key")),
            PayoutMethodData::Bank(Bank::PixEmv(_)) => Err(unsupported_enroll_rail("Pix EMV")),
            PayoutMethodData::Bank(Bank::OpenBanking(_)) => {
                Err(unsupported_enroll_rail("open banking"))
            }
            PayoutMethodData::Bank(Bank::Trustly(_)) => Err(unsupported_enroll_rail("Trustly")),
            PayoutMethodData::Bank(Bank::Payshap(_)) => Err(unsupported_enroll_rail("Payshap")),
            PayoutMethodData::Bank(Bank::PayshapProxy(_)) => {
                Err(unsupported_enroll_rail("Payshap proxy"))
            }
            PayoutMethodData::Wallet(_) => Err(unsupported_enroll_rail("wallet")),
            PayoutMethodData::BankRedirect(_) => Err(unsupported_enroll_rail("bank redirect")),
            PayoutMethodData::Passthrough(_) => Err(unsupported_enroll_rail("passthrough")),
            PayoutMethodData::GiftCard(_) => Err(unsupported_enroll_rail("gift card")),
        }
    }
}

/// Builds the error for a payout rail Stripe cannot enroll as an external account.
fn unsupported_enroll_rail(rail: &str) -> error_stack::Report<IntegrationError> {
    report!(IntegrationError::NotSupported {
        message: format!("{rail} enrollment"),
        connector: "stripe",
        context: IntegrationErrorContext {
            additional_context: Some(
                "Stripe external accounts are created from ACH bank details".to_string(),
            ),
            suggested_action: Some("Send the payout method as an ACH bank transfer".to_string()),
            doc_url: None,
        },
    })
}

impl<T: PaymentMethodDataTypes + Debug + Send + Sync + 'static + Serialize>
    TryFrom<ResponseRouterData<StripeConnectRecipientAccountCreateResponse, Self>>
    for RouterDataV2<
        PayoutEnrollDisburseAccount,
        PayoutFlowData,
        PayoutEnrollDisburseAccountRequest<T>,
        PayoutEnrollDisburseAccountResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<StripeConnectRecipientAccountCreateResponse, Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            response: Ok(PayoutEnrollDisburseAccountResponse {
                merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
                payout_status: common_enums::PayoutStatus::RequiresCreation,
                connector_payout_id: Some(item.response.id.clone()),
                status_code: item.http_code,
            }),
            ..item.router_data
        })
    }
}

// =============================================================================
// ERROR RESPONSE
// =============================================================================

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectErrorResponse {
    pub error: StripeConnectError,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StripeConnectError {
    pub code: Option<String>,
    pub message: String,
    pub decline_code: Option<String>,
    pub advice_code: Option<String>,
    pub network_advice_code: Option<String>,
    pub network_decline_code: Option<String>,
}
