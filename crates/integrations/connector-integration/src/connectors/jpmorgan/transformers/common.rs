use super::*;

pub(super) type Error = error_stack::Report<IntegrationError>;
pub(super) type ResponseError = error_stack::Report<ConnectorError>;

const JPMORGAN_GETTING_STARTED_DOC: &str =
    "https://developer.payments.jpmorgan.com/docs/commerce-solutions/online-payments/guides/getting-started";

const MAX_ORDER_NUMBER_LENGTH: usize = 40;

fn build_address(
    details: Option<&domain_types::payment_address::AddressDetails>,
    postal_code: Option<Secret<String>>,
) -> Option<requests::JpmorganAddress> {
    let address = requests::JpmorganAddress {
        line1: details.and_then(|details| details.line1.clone()),
        line2: details.and_then(|details| details.line2.clone()),
        city: details.and_then(|details| details.city.clone()),
        state: details.and_then(|details| {
            details
                .to_state_code_as_optional()
                .ok()
                .flatten()
                .or_else(|| details.get_optional_state())
        }),
        postal_code: postal_code.or_else(|| details.and_then(|details| details.zip.clone())),
        country_code: details
            .and_then(|details| details.country)
            .map(common_enums::CountryAlpha2::from_alpha2_to_alpha3),
    };
    (address.line1.is_some()
        || address.line2.is_some()
        || address.city.is_some()
        || address.state.is_some()
        || address.postal_code.is_some()
        || address.country_code.is_some())
    .then_some(address)
}

fn build_phone(
    phone: Option<&domain_types::payment_address::PhoneDetails>,
) -> Option<requests::JpmorganPhone> {
    let phone = phone?;
    let phone_number = phone.number.clone()?;
    Some(requests::JpmorganPhone {
        country_code: phone
            .country_code
            .as_deref()
            .and_then(|code| code.trim_start_matches('+').parse::<u16>().ok())
            .filter(|code| (1..=999).contains(code)),
        phone_number,
    })
}

pub(super) fn build_account_holder(
    resource: &PaymentFlowData,
    email: Option<&common_utils::Email>,
) -> Option<requests::JpmorganAccountHolder> {
    let billing = resource.address.get_payment_method_billing();
    let details = billing
        .and_then(|billing| billing.address.as_ref())
        .or_else(|| {
            resource
                .l2_l3_data
                .as_deref()
                .and_then(|data| data.billing_details.as_ref())
        });
    let holder = requests::JpmorganAccountHolder {
        first_name: details.and_then(|details| details.first_name.clone()),
        last_name: details.and_then(|details| details.last_name.clone()),
        billing_address: build_address(details, None),
        email: billing
            .and_then(|billing| billing.email.clone())
            .or_else(|| email.cloned()),
        phone: build_phone(billing.and_then(|billing| billing.phone.as_ref())),
    };
    (holder.first_name.is_some()
        || holder.last_name.is_some()
        || holder.billing_address.is_some()
        || holder.email.is_some()
        || holder.phone.is_some())
    .then_some(holder)
}

/// Shipping details are independent of Level 2 data. Keep the Level 2 ZIP
/// fallback for callers that supply their shipping destination there.
pub(super) fn build_ship_to(
    l2_l3_data: Option<&L2L3Data>,
    address: &domain_types::payment_address::PaymentAddress,
) -> Option<requests::JpmorganShipTo> {
    let shipping = address.get_shipping();
    let details = shipping
        .and_then(|shipping| shipping.address.as_ref())
        .or_else(|| l2_l3_data.and_then(|l2_l3_data| l2_l3_data.shipping_details.as_ref()));
    let ship_to = requests::JpmorganShipTo {
        shipping_address: build_address(
            details,
            l2_l3_data.and_then(|l2_l3_data| l2_l3_data.get_shipping_zip()),
        ),
        first_name: details.and_then(|details| details.first_name.clone()),
        last_name: details.and_then(|details| details.last_name.clone()),
        email: shipping.and_then(|shipping| shipping.email.clone()),
        phone: build_phone(shipping.and_then(|shipping| shipping.phone.as_ref())),
    };
    (ship_to.shipping_address.is_some()
        || ship_to.first_name.is_some()
        || ship_to.last_name.is_some()
        || ship_to.email.is_some()
        || ship_to.phone.is_some())
    .then_some(ship_to)
}

fn sanitize_order_number(value: &str) -> Option<String> {
    let order_number: String = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '-'))
        .take(MAX_ORDER_NUMBER_LENGTH)
        .collect();

    (!order_number.trim().is_empty()).then_some(order_number)
}

pub(super) fn merchant_order_number(
    merchant_order_id: Option<&str>,
    reference: &str,
) -> Option<String> {
    merchant_order_id
        .and_then(sanitize_order_number)
        .or_else(|| sanitize_order_number(reference))
}

/// Build an `IntegrationErrorContext` for a missing JPMorgan connector config field.
fn jpmorgan_missing_field_context(field_name: &str) -> IntegrationErrorContext {
    IntegrationErrorContext {
        suggested_action: Some(format!(
            "Set the '{}' field in the JPMorgan connector configuration. This is required \
             by JPMorgan's Online Payments API for every payment request.",
            field_name
        )),
        doc_url: Some(JPMORGAN_GETTING_STARTED_DOC.to_owned()),
        additional_context: Some(format!(
            "JPMorgan requires '{}' as a mandatory field in the merchant software or \
             connector configuration.",
            field_name
        )),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JpmorganAuthType {
    pub client_id: Secret<String>,
    pub thumbprint: Secret<String>,
    pub private_key: Secret<String>,
    pub resource_id: Secret<String>,
    pub merchant_id: HashMap<common_enums::Currency, Secret<String>>,
    pub company_name: Option<Secret<String>>,
    pub product_name: Option<Secret<String>>,
    pub merchant_purchase_description: Option<Secret<String>>,
    pub statement_descriptor: Option<Secret<String>>,
}

impl TryFrom<&ConnectorSpecificConfig> for JpmorganAuthType {
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Jpmorgan {
                client_id,
                thumbprint,
                private_key,
                resource_id,
                merchant_id,
                company_name,
                product_name,
                merchant_purchase_description,
                statement_descriptor,
                ..
            } => Ok(Self {
                client_id: client_id.clone(),
                thumbprint: thumbprint.clone(),
                private_key: private_key.clone(),
                resource_id: resource_id.clone(),
                merchant_id: merchant_id.clone(),
                company_name: company_name.clone(),
                product_name: product_name.clone(),
                merchant_purchase_description: merchant_purchase_description.clone(),
                statement_descriptor: statement_descriptor.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

const JPMORGAN_OAUTH_DOC: &str =
    "https://developer.payments.jpmorgan.com/api/commerce/online-payments/oauth-authentication";
const CLIENT_ASSERTION_TYPE: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
const CLIENT_ASSERTION_TTL_SECONDS: i64 = 300;

fn invalid_oauth_config(field: &'static str) -> IntegrationError {
    IntegrationError::InvalidConnectorConfig {
        config: field,
        context: IntegrationErrorContext {
            doc_url: Some(JPMORGAN_OAUTH_DOC.to_string()),
            ..Default::default()
        },
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct JpmorganClientAssertionClaims {
    jti: String,
    iat: i64,
    exp: i64,
    aud: String,
    iss: Secret<String>,
    sub: Secret<String>,
}

impl JpmorganAuthType {
    pub(in crate::connectors::jpmorgan) fn merchant_id_for_currency(
        &self,
        currency: common_enums::Currency,
    ) -> Result<Secret<String>, Error> {
        self.merchant_id
            .get(&currency)
            .filter(|merchant_id| !merchant_id.peek().trim().is_empty())
            .cloned()
            .ok_or_else(|| IntegrationError::InvalidConnectorConfig {
                config: "merchant_id",
                context: IntegrationErrorContext {
                    suggested_action: Some(format!(
                        "Set a non-empty JPMorgan merchant_id.{currency} in the connector configuration.",
                    )),
                    ..Default::default()
                },
            }.into())
    }

    fn validate_credentials(&self) -> Result<(), Error> {
        for (value, name) in [
            (self.client_id.peek().as_str(), "client_id"),
            (self.thumbprint.peek().as_str(), "thumbprint"),
            (self.private_key.peek().as_str(), "private_key"),
            (self.resource_id.peek().as_str(), "resource_id"),
        ] {
            if value.trim().is_empty() {
                return Err(invalid_oauth_config(name).into());
            }
        }
        Ok(())
    }

    pub(in crate::connectors::jpmorgan) fn token_headers(
        &self,
    ) -> Result<Vec<(String, Maskable<String>)>, Error> {
        self.validate_credentials()?;
        Ok(vec![(
            super::super::headers::CONTENT_TYPE.to_string(),
            "application/x-www-form-urlencoded".to_string().into(),
        )])
    }

    pub(in crate::connectors::jpmorgan) fn token_url(
        secondary_base_url: Option<&str>,
    ) -> Result<String, Error> {
        let base_url =
            secondary_base_url.ok_or(IntegrationError::FailedToObtainIntegrationUrl {
                context: IntegrationErrorContext {
                    doc_url: Some(JPMORGAN_OAUTH_DOC.to_string()),
                    suggested_action: Some(
                        "Set JPMorgan secondary_base_url to the HTTPS OAuth host.".to_string(),
                    ),
                    ..Default::default()
                },
            })?;
        let token_url = url::Url::parse(base_url)
            .change_context(invalid_oauth_config("secondary_base_url"))?
            .join("/adfs/oauth2/token")
            .change_context(invalid_oauth_config("secondary_base_url"))?;

        Ok(token_url.to_string())
    }

    pub(in crate::connectors::jpmorgan) fn token_request(
        &self,
        secondary_base_url: Option<&str>,
    ) -> Result<requests::JpmorganTokenRequest, Error> {
        self.validate_credentials()?;
        let token_url = Self::token_url(secondary_base_url)?;
        let thumbprint = &self.thumbprint;
        let private_key = &self.private_key;
        let resource_id = &self.resource_id;
        let kid = thumbprint
            .peek()
            .trim()
            .replace(':', "")
            .to_ascii_uppercase();
        if kid.is_empty() || !kid.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid_oauth_config("thumbprint").into());
        }
        let pem = super::super::BASE64_ENGINE
            .decode(private_key.peek())
            .change_context(invalid_oauth_config("private_key"))?;
        let signing_key = jsonwebtoken::EncodingKey::from_rsa_pem(&pem)
            .change_context(invalid_oauth_config("private_key"))?;
        let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
        header.typ = Some("JWT".to_string());
        header.kid = Some(kid);
        let now = common_utils::date_time::now_unix_timestamp();
        let claims = JpmorganClientAssertionClaims {
            jti: common_utils::fp_utils::generate_uuid_v4(),
            iat: now,
            exp: now + CLIENT_ASSERTION_TTL_SECONDS,
            aud: token_url,
            iss: self.client_id.clone(),
            sub: self.client_id.clone(),
        };
        let assertion = jsonwebtoken::encode(&header, &claims, &signing_key)
            .change_context(invalid_oauth_config("private_key"))?;
        Ok(requests::JpmorganTokenRequest {
            grant_type: "client_credentials".to_string(),
            client_id: self.client_id.clone(),
            client_assertion_type: CLIENT_ASSERTION_TYPE.to_string(),
            client_assertion: Secret::new(assertion),
            resource: resource_id.clone(),
        })
    }
}

pub(super) fn map_capture_method(
    capture_method: Option<CaptureMethod>,
) -> Result<requests::CapMethod, error_stack::Report<IntegrationError>> {
    match capture_method {
        Some(CaptureMethod::Automatic) | None => Ok(requests::CapMethod::Now),
        Some(CaptureMethod::Manual) => Ok(requests::CapMethod::Manual),
        Some(CaptureMethod::Scheduled)
        | Some(CaptureMethod::ManualMultiple)
        | Some(CaptureMethod::SequentialAutomatic) => {
            Err(error_stack::report!(IntegrationError::NotSupported {
                message: "Capture Method".to_string(),
                connector: "Jpmorgan",
                context: Default::default(),
            }))
        }
    }
}

pub(super) fn map_payment_channel_to_jpmorgan_merchant_sales_channel_name(
    payment_channel: Option<&common_enums::PaymentChannel>,
) -> Option<requests::JpmorganMerchantSalesChannelName> {
    match payment_channel {
        Some(common_enums::PaymentChannel::MailOrder) => {
            Some(requests::JpmorganMerchantSalesChannelName::MailOrder)
        }
        Some(common_enums::PaymentChannel::TelephoneOrder) => {
            Some(requests::JpmorganMerchantSalesChannelName::TelephoneOrder)
        }
        Some(_) | None => None,
    }
}

pub(super) fn get_statement_descriptor(
    descriptor: Option<&domain_types::connector_types::BillingDescriptor>,
) -> Option<String> {
    descriptor.and_then(|descriptor| descriptor.statement_descriptor.clone())
}

pub(super) fn map_partial_authorization_support(
    enable_partial_authorization: Option<bool>,
) -> requests::JpmorganPartialAuthorizationSupport {
    if enable_partial_authorization == Some(true) {
        requests::JpmorganPartialAuthorizationSupport::Supported
    } else {
        requests::JpmorganPartialAuthorizationSupport::NotSupported
    }
}

pub(in crate::connectors::jpmorgan) fn payments_response_data(
    item: &responses::JpmorganPaymentsResponse,
    http_code: u16,
) -> Result<PaymentsResponseData, ResponseError> {
    let card = item
        .payment_method_type
        .as_ref()
        .and_then(|method| method.card.as_ref());
    let network = card.and_then(|card| card.network_response.as_ref());
    let network_txn_id = network.and_then(|network| network.network_transaction_id.clone());
    let network_txn_link_id = network.and_then(|network| network.transaction_link_id.clone());

    Ok(PaymentsResponseData::TransactionResponse {
        resource_id: ResponseId::ConnectorTransactionId(item.transaction_id.clone()),
        redirection_data: None,
        mandate_reference: card.and_then(responses::Card::safetech_mandate_reference),
        connector_metadata: None,
        network_txn_id,
        network_txn_link_id,
        connector_response_reference_id: Some(item.request_id.clone()),
        incremental_authorization_allowed: None,
        // responseCode is textual ("APPROVED", "NSF"); the HTTP status is the status code.
        status_code: http_code,
        splits: None,
        payment_account_reference: None,
    })
}

type PartialAuthorizationAmounts = (
    Option<common_utils::types::Money>,
    Option<common_utils::types::Money>,
    Option<common_utils::types::Money>,
);

pub(super) fn get_partial_authorization_amounts(
    response: &responses::JpmorganPaymentsResponse,
    capture_method: Option<CaptureMethod>,
    enable_partial_authorization: Option<bool>,
    currency: common_enums::Currency,
    http_code: u16,
) -> Result<PartialAuthorizationAmounts, ResponseError> {
    if response.partial_authorization != Some(true) {
        return Ok((None, None, None));
    }

    let (amount_captured, amount_capturable) = match capture_method {
        Some(CaptureMethod::Manual) | Some(CaptureMethod::ManualMultiple) => {
            (None, response.amount)
        }
        _ => (response.amount, Some(MinorUnit::zero())),
    };

    let amount_authorized = enable_partial_authorization
        .filter(|flag| *flag)
        .and(response.amount);
    let to_money = |amount| {
        utils::response_amount_to_money(
            &common_utils::types::MinorUnitForConnector,
            amount,
            currency,
            http_code,
            domain_types::connector_types::ConnectorEnum::Jpmorgan,
        )
    };

    Ok((
        amount_captured.map(to_money).transpose()?,
        amount_capturable.map(to_money).transpose()?,
        amount_authorized.map(to_money).transpose()?,
    ))
}

/// Build the `response` field for a JPMorgan payments flow: `Err(ErrorResponse)`
/// when the transaction was declined/errored, otherwise `Ok(PaymentsResponseData)`.
pub(super) fn build_payments_response_result(
    response: &responses::JpmorganPaymentsResponse,
    http_code: u16,
    status: AttemptStatus,
) -> Result<Result<PaymentsResponseData, ErrorResponse>, ResponseError> {
    if is_payment_failure(status) {
        let diagnostics = response.network_diagnostics();
        Ok(Err(ErrorResponse {
            attempt_status: Some(FlowStatus::Payment(status)),
            code: response.response_code.clone(),
            message: response
                .response_message
                .clone()
                .unwrap_or_else(|| NO_ERROR_MESSAGE.to_string()),
            reason: response.response_message.clone(),
            status_code: http_code,
            connector_transaction_id: Some(response.transaction_id.clone()),
            network_decline_code: diagnostics.network_decline_code,
            network_advice_code: diagnostics.network_advice_code,
            network_error_message: diagnostics.network_error_message,
            typed_connector_response: None,
            raw_connector_response: None,
            raw_connector_request: None,
            typed_connector_request: None,
        }))
    } else {
        Ok(Ok(payments_response_data(response, http_code)?))
    }
}

pub(in crate::connectors::jpmorgan) fn refunds_response_data(
    item: &responses::JpmorganRefundResponse,
    http_code: u16,
) -> Result<RefundsResponseData, ResponseError> {
    let refund_status = responses::RefundStatus::from((
        item.response_status.clone(),
        item.transaction_state.clone(),
    ))
    .into();

    Ok(RefundsResponseData {
        connector_refund_id: item.transaction_id.clone(),
        refund_status,
        // responseCode is textual ("APPROVED", "NSF"); the HTTP status is the status code.
        status_code: http_code,
        acquirer_reference_number: None,
    })
}

impl TryFrom<&JpmorganAuthType> for requests::JpmorganMerchant {
    type Error = Error;
    fn try_from(auth: &JpmorganAuthType) -> Result<Self, Self::Error> {
        Ok(Self {
            merchant_software: requests::JpmorganMerchantSoftware {
                company_name: auth.company_name.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "company_name",
                        context: jpmorgan_missing_field_context("company_name"),
                    },
                )?,
                product_name: auth.product_name.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "product_name",
                        context: jpmorgan_missing_field_context("product_name"),
                    },
                )?,
            },
            soft_merchant: auth.merchant_purchase_description.clone().map(|d| {
                requests::JpmorganSoftMerchant {
                    merchant_purchase_description: d,
                }
            }),
        })
    }
}
