use crate::{
    errors::{IntegrationError, IntegrationErrorContext},
    state_codes::convert_state_to_code,
    utils::{
        convert_canada_state_to_code, convert_us_state_to_code, missing_field_err, Error,
        ForeignTryFrom,
    },
};

use common_enums::ProductType;
use common_utils::{ext_traits::ConfigExt, Email, MinorUnit, Money};
use hyperswitch_masking::{PeekInterface, Secret, SerializableSecret};

#[derive(Clone, Default, Debug)]
pub struct PaymentAddress {
    shipping: Option<Address>,
    billing: Option<Address>,
    unified_payment_method_billing: Option<Address>,
    payment_method_billing: Option<Address>,
}

impl PaymentAddress {
    pub fn new(
        shipping: Option<Address>,
        billing: Option<Address>,
        payment_method_billing: Option<Address>,
        should_unify_address: Option<bool>,
    ) -> Self {
        // billing -> .billing, this is the billing details passed in the root of payments request
        // payment_method_billing -> .payment_method_data.billing

        let unified_payment_method_billing = if should_unify_address.unwrap_or(true) {
            // Merge the billing details field from both `payment.billing` and `payment.payment_method_data.billing`
            // The unified payment_method_billing will be used as billing address and passed to the connector module
            // This unification is required in order to provide backwards compatibility
            // so that if `payment.billing` is passed it should be sent to the connector module
            // Unify the billing details with `payment_method_data.billing`
            payment_method_billing
                .as_ref()
                .map(|payment_method_billing| {
                    payment_method_billing
                        .clone()
                        .unify_address(billing.as_ref())
                })
                .or(billing.clone())
        } else {
            payment_method_billing.clone()
        };

        Self {
            shipping,
            billing,
            unified_payment_method_billing,
            payment_method_billing,
        }
    }

    pub fn get_shipping(&self) -> Option<&Address> {
        self.shipping.as_ref()
    }

    pub fn get_payment_method_billing(&self) -> Option<&Address> {
        self.unified_payment_method_billing.as_ref()
    }

    /// Unify the billing details from `payment_method_data.[payment_method_data].billing details`.
    pub fn unify_with_payment_method_data_billing(
        self,
        payment_method_data_billing: Option<Address>,
    ) -> Self {
        // Unify the billing details with `payment_method_data.billing_details`
        let unified_payment_method_billing = payment_method_data_billing
            .map(|payment_method_data_billing| {
                payment_method_data_billing.unify_address(self.get_payment_method_billing())
            })
            .or(self.get_payment_method_billing().cloned());

        Self {
            shipping: self.shipping,
            billing: self.billing,
            unified_payment_method_billing,
            payment_method_billing: self.payment_method_billing,
        }
    }

    pub fn get_request_payment_method_billing(&self) -> Option<&Address> {
        self.payment_method_billing.as_ref()
    }

    pub fn get_payment_billing(&self) -> Option<&Address> {
        self.billing.as_ref()
    }
}

#[derive(Default, Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    /// Provide the address details
    pub address: Option<AddressDetails>,

    pub phone: Option<PhoneDetails>,

    pub email: Option<Email>,
}

impl SerializableSecret for Address {}

impl Address {
    /// Unify the address, giving priority to `self` when details are present in both
    pub fn unify_address(self, other: Option<&Self>) -> Self {
        let other_address_details = other.and_then(|address| address.address.as_ref());
        Self {
            address: self
                .address
                .map(|address| address.unify_address_details(other_address_details))
                .or(other_address_details.cloned()),
            email: self.email.or(other.and_then(|other| other.email.clone())),
            phone: self.phone.or(other.and_then(|other| other.phone.clone())),
        }
    }
}

impl Address {
    pub fn get_email(&self) -> Result<Email, Error> {
        self.email.clone().ok_or_else(missing_field_err("email"))
    }

    pub fn get_phone_with_country_code(
        &self,
    ) -> Result<Secret<String>, error_stack::Report<crate::errors::IntegrationError>> {
        self.phone
            .clone()
            .map(|phone_details| phone_details.get_number_with_country_code())
            .transpose()?
            .ok_or_else(missing_field_err("phone"))
    }

    /// The phone number on its own, without the country code.
    ///
    /// Unlike [`Self::get_phone_with_country_code`], which returns the two
    /// joined into one string and errors when absent, this leaves them separate
    /// for connectors that model them as distinct fields.
    pub fn get_optional_phone_number(&self) -> Option<Secret<String>> {
        self.phone
            .as_ref()
            .and_then(|phone_details| phone_details.number.clone())
    }

    /// The dialling code on its own. Pairs with
    /// [`Self::get_optional_phone_number`].
    pub fn get_optional_phone_country_code(&self) -> Option<String> {
        self.phone
            .as_ref()
            .and_then(|phone_details| phone_details.country_code.clone())
    }

    pub fn get_optional_country(&self) -> Option<common_enums::CountryAlpha2> {
        self.address
            .as_ref()
            .and_then(|billing_details| billing_details.country)
    }

    pub fn get_optional_full_name(&self) -> Option<Secret<String>> {
        self.address
            .as_ref()
            .and_then(|billing_address| billing_address.get_optional_full_name())
    }

    pub fn get_optional_first_name(&self) -> Option<Secret<String>> {
        self.address
            .as_ref()
            .and_then(|billing_address| billing_address.get_optional_first_name())
    }

    pub fn get_optional_last_name(&self) -> Option<Secret<String>> {
        self.address
            .as_ref()
            .and_then(|billing_address| billing_address.get_optional_last_name())
    }

    /// Phone number in E.123 international format (`+<country><number>`).
    /// `None` when the address has no phone or no number.
    pub fn get_e123_phone_number(&self) -> Option<Secret<String>> {
        self.phone.as_ref()?.get_e123_phone_number()
    }
}

// used by customers also, could be moved outside
/// Address details
#[derive(Clone, Debug, Eq, serde::Deserialize, serde::Serialize, PartialEq)]
pub struct StateDetails {
    name: Option<Secret<String>>,
    code: Option<Secret<String>>,
}

fn invalid_state_code(context: &'static str) -> error_stack::Report<IntegrationError> {
    error_stack::report!(IntegrationError::InvalidDataFormat {
        field_name: "address.state_code_iso",
        context: IntegrationErrorContext {
            additional_context: Some(context.to_string()),
            ..Default::default()
        },
    })
}

fn normalize_state_code_iso(
    state_code_iso: Secret<String>,
    country: Option<common_enums::CountryAlpha2>,
) -> Result<Secret<String>, error_stack::Report<IntegrationError>> {
    let state_code = state_code_iso.peek();
    let normalized_code = match state_code.split_once('-') {
        Some((country_prefix, subdivision_code))
            if !country_prefix.is_empty()
                && !subdivision_code.is_empty()
                && !subdivision_code.contains('-') =>
        {
            if country
                .is_some_and(|country| !country_prefix.eq_ignore_ascii_case(&country.to_string()))
            {
                return Err(invalid_state_code(
                    "The ISO 3166-2 state-code country prefix must match country_alpha2_code",
                ));
            }
            subdivision_code
        }
        Some(_) => {
            return Err(invalid_state_code(
                "Expected an ISO 3166-2 code in CC-SUBDIVISION format",
            ));
        }
        None => state_code.as_str(),
    };

    if normalized_code.is_empty()
        || !normalized_code
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        return Err(invalid_state_code(
            "The ISO 3166-2 subdivision component must contain only alphanumeric characters",
        ));
    }

    Ok(Secret::new(normalized_code.to_ascii_uppercase()))
}

impl
    ForeignTryFrom<(
        Option<Secret<String>>,
        Option<Secret<String>>,
        Option<common_enums::CountryAlpha2>,
    )> for StateDetails
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (name, supplied_iso_code, country): (
            Option<Secret<String>>,
            Option<Secret<String>>,
            Option<common_enums::CountryAlpha2>,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let supplied_iso_code = supplied_iso_code.filter(|code| !code.peek().trim().is_empty());
        let code = match supplied_iso_code.as_ref() {
            Some(code) => Some(normalize_state_code_iso(code.clone(), country)?),
            None => name.as_ref().and_then(|name| {
                country.and_then(|country| {
                    let state_name = name.peek();
                    match country {
                        common_enums::CountryAlpha2::US => {
                            let code = convert_us_state_to_code(state_name);
                            (state_name.len() == 2 || code != state_name.as_str()).then_some(code)
                        }
                        common_enums::CountryAlpha2::CA => {
                            let code = convert_canada_state_to_code(state_name);
                            (state_name.len() == 2 || code != state_name.as_str()).then_some(code)
                        }
                        country => convert_state_to_code(country, state_name).map(str::to_owned),
                    }
                    .map(Secret::new)
                })
            }),
        };

        Ok(Self { name, code })
    }
}

impl StateDetails {
    pub fn from_name(name: Secret<String>) -> Self {
        Self {
            name: Some(name),
            code: None,
        }
    }

    pub fn from_code(code: Secret<String>) -> Self {
        Self {
            name: None,
            code: Some(code),
        }
    }

    pub fn code(&self) -> Option<&Secret<String>> {
        self.code.as_ref()
    }

    pub fn name(&self) -> Option<&Secret<String>> {
        self.name.as_ref()
    }

    pub fn code_or_name(&self) -> Option<&Secret<String>> {
        self.code().or_else(|| self.name())
    }

    pub fn name_or_code(&self) -> Option<&Secret<String>> {
        self.name().or_else(|| self.code())
    }
}

#[derive(Clone, Default, Debug, Eq, serde::Deserialize, serde::Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddressDetails {
    /// The city, district, suburb, town, or village of the address.
    pub city: Option<Secret<String>>,

    /// The two-letter ISO 3166-1 alpha-2 country code (e.g., US, GB).
    pub country: Option<common_enums::CountryAlpha2>,

    /// The first line of the street address or P.O. Box.
    pub line1: Option<Secret<String>>,

    /// The second line of the street address or P.O. Box (e.g., apartment, suite, unit, or building).
    pub line2: Option<Secret<String>>,

    /// The third line of the street address, if applicable.
    pub line3: Option<Secret<String>>,

    /// The zip/postal code for the address
    pub zip: Option<Secret<String>>,

    /// The address state
    /// State/province name or ISO 3166-2 subdivision code.
    pub state: Option<StateDetails>,

    /// The first name for the address
    pub first_name: Option<Secret<String>>,

    /// The last name for the address
    pub last_name: Option<Secret<String>>,

    pub origin_zip: Option<Secret<String>>,
}

impl AddressDetails {
    pub fn get_optional_full_name(&self) -> Option<Secret<String>> {
        match (self.first_name.as_ref(), self.last_name.as_ref()) {
            (Some(first_name), Some(last_name)) => Some(Secret::new(format!(
                "{} {}",
                first_name.peek(),
                last_name.peek()
            ))),
            (Some(name), None) | (None, Some(name)) => Some(name.to_owned()),
            _ => None,
        }
    }

    pub fn get_optional_first_name(&self) -> Option<Secret<String>> {
        self.first_name.clone()
    }

    pub fn get_optional_last_name(&self) -> Option<Secret<String>> {
        self.last_name.clone()
    }

    pub fn unify_address_details(self, other: Option<&Self>) -> Self {
        if let Some(other) = other {
            let (first_name, last_name) = if self
                .first_name
                .as_ref()
                .is_some_and(|first_name| !first_name.is_empty_after_trim())
            {
                (self.first_name, self.last_name)
            } else {
                (other.first_name.clone(), other.last_name.clone())
            };

            Self {
                first_name,
                last_name,
                city: self.city.or(other.city.clone()),
                country: self.country.or(other.country),
                line1: self.line1.or(other.line1.clone()),
                line2: self.line2.or(other.line2.clone()),
                line3: self.line3.or(other.line3.clone()),
                zip: self.zip.or(other.zip.clone()),
                state: self.state.or(other.state.clone()),
                origin_zip: self.origin_zip.clone().or(other.origin_zip.clone()),
            }
        } else {
            self
        }
    }
}

impl AddressDetails {
    pub fn get_first_name(&self) -> Result<&Secret<String>, Error> {
        self.first_name
            .as_ref()
            .ok_or_else(missing_field_err("address.first_name"))
    }

    pub fn get_last_name(&self) -> Result<&Secret<String>, Error> {
        self.last_name
            .as_ref()
            .ok_or_else(missing_field_err("address.last_name"))
    }

    pub fn get_full_name(&self) -> Result<Secret<String>, Error> {
        let first_name = self.get_first_name()?.peek().to_owned();
        let last_name = self
            .get_last_name()
            .ok()
            .cloned()
            .unwrap_or(Secret::new("".to_string()));
        let last_name = last_name.peek();
        let full_name = format!("{first_name} {last_name}").trim().to_string();
        Ok(Secret::new(full_name))
    }

    pub fn get_line1(&self) -> Result<&Secret<String>, Error> {
        self.line1
            .as_ref()
            .ok_or_else(missing_field_err("address.line1"))
    }

    pub fn get_city(&self) -> Result<&Secret<String>, Error> {
        self.city
            .as_ref()
            .ok_or_else(missing_field_err("address.city"))
    }

    pub fn get_state(&self) -> Result<&Secret<String>, Error> {
        self.state
            .as_ref()
            .and_then(StateDetails::name_or_code)
            .ok_or_else(missing_field_err("address.state"))
    }

    pub fn get_line2(&self) -> Result<&Secret<String>, Error> {
        self.line2
            .as_ref()
            .ok_or_else(missing_field_err("address.line2"))
    }

    pub fn get_zip(&self) -> Result<&Secret<String>, Error> {
        self.zip
            .as_ref()
            .ok_or_else(missing_field_err("address.zip"))
    }

    pub fn get_country(&self) -> Result<&common_enums::CountryAlpha2, Error> {
        self.country
            .as_ref()
            .ok_or_else(missing_field_err("address.country"))
    }

    pub fn get_combined_address_line(&self) -> Result<Secret<String>, Error> {
        Ok(Secret::new(format!(
            "{},{}",
            self.get_line1()?.peek(),
            self.get_line2()?.peek()
        )))
    }

    /// Join `line1` and `line2` into a single street line, space-separated.
    ///
    /// Unlike [`Self::get_combined_address_line`], this never errors: it returns
    /// whichever line is present, or `None` when neither is. Use it for
    /// connectors that model the street as one optional field, where a missing
    /// `line2` — the common case — must not fail the request.
    pub fn get_optional_combined_address_line(&self) -> Option<Secret<String>> {
        match (self.line1.as_ref(), self.line2.as_ref()) {
            (Some(line1), Some(line2)) => {
                Some(Secret::new(format!("{} {}", line1.peek(), line2.peek())))
            }
            (Some(line), None) | (None, Some(line)) => Some(line.clone()),
            (None, None) => None,
        }
    }

    pub fn get_optional_line1(&self) -> Option<Secret<String>> {
        self.line1.clone()
    }
    pub fn get_optional_line2(&self) -> Option<Secret<String>> {
        self.line2.clone()
    }
    pub fn get_optional_city(&self) -> Option<Secret<String>> {
        self.city.clone()
    }
    pub fn get_optional_country(&self) -> Option<common_enums::CountryAlpha2> {
        self.country
    }
    /// Returns the supplied state representation, regardless of whether it is
    /// a state name or an ISO subdivision code.
    pub fn get_optional_state(&self) -> Option<Secret<String>> {
        self.state
            .as_ref()
            .and_then(StateDetails::name_or_code)
            .cloned()
    }

    /// Returns only an ISO subdivision code. A state name is intentionally not
    /// converted here because conversion depends on the connector's needs.
    pub fn get_optional_state_code_iso(&self) -> Option<Secret<String>> {
        self.state.as_ref().and_then(StateDetails::code).cloned()
    }

    pub fn to_state_code(&self) -> Result<Secret<String>, Error> {
        if let Some(state_code) = self.state.as_ref().and_then(StateDetails::code) {
            return Ok(state_code.clone());
        }
        let country = self.get_country()?;
        let state = self.get_state()?;
        match country {
            common_enums::CountryAlpha2::US => Ok(Secret::new(
                convert_us_state_to_code(&state.peek().to_string()).to_string(),
            )),
            common_enums::CountryAlpha2::CA => Ok(Secret::new(
                convert_canada_state_to_code(&state.peek().to_string()).to_string(),
            )),
            country => Ok(convert_state_to_code(*country, state.peek())
                .map(|code| Secret::new(code.to_string()))
                .unwrap_or_else(|| state.clone())),
        }
    }

    pub fn to_state_code_as_optional(&self) -> Result<Option<Secret<String>>, Error> {
        self.state
            .as_ref()
            .map(|state| match state.code() {
                Some(value) => Ok(value.clone()),
                None => match state.name() {
                    Some(value) if value.peek().len() == 2 => Ok(value.clone()),
                    Some(_) => self.to_state_code(),
                    None => Err(missing_field_err("address.state")()),
                },
            })
            .transpose()
    }

    /// Prefixes a short subdivision code with the address country when available.
    pub fn get_optional_country_prefixed_state_code(&self) -> Option<Secret<String>> {
        let state = self.to_state_code_as_optional().ok().flatten()?;
        let code = state.peek();
        match self.get_optional_country() {
            Some(country)
                if (1..=3).contains(&code.len())
                    && code.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
            {
                Some(Secret::new(format!(
                    "{country}-{}",
                    code.to_ascii_uppercase()
                )))
            }
            _ => Some(state),
        }
    }

    pub fn get_optional_zip(&self) -> Option<Secret<String>> {
        self.zip.clone()
    }
}

#[derive(Debug, Clone, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct PhoneDetails {
    /// The contact number
    pub number: Option<Secret<String>>,
    /// The country code attached to the number
    pub country_code: Option<String>,
}

impl PhoneDetails {
    pub fn get_country_code(&self) -> Result<String, Error> {
        self.country_code
            .clone()
            .ok_or_else(missing_field_err("billing.phone.country_code"))
    }
    pub fn extract_country_code(&self) -> Result<String, Error> {
        self.get_country_code()
            .map(|cc| cc.trim_start_matches('+').to_string())
    }
    pub fn get_number(&self) -> Result<Secret<String>, Error> {
        self.number
            .clone()
            .ok_or_else(missing_field_err("billing.phone.number"))
    }
    pub fn get_number_with_country_code(&self) -> Result<Secret<String>, Error> {
        let number = self.get_number()?;
        let country_code = self.get_country_code()?;
        Ok(Secret::new(format!("{}{}", country_code, number.peek())))
    }
    pub fn get_number_with_hash_country_code(&self) -> Result<Secret<String>, Error> {
        let number = self.get_number()?;
        let country_code = self.get_country_code()?;
        let number_without_plus = country_code.trim_start_matches('+');
        Ok(Secret::new(format!(
            "{}#{}",
            number_without_plus,
            number.peek()
        )))
    }

    /// Format a phone number in E.123 international notation (`+<country><number>`).
    /// Fails soft: an unusable part yields the best string available rather than
    /// erroring or dropping the number.
    ///
    /// The number is emitted *compact* (`+447700900123`), without E.123's optional
    /// visual separators — grouping digits correctly is country-specific and there's
    /// no phone-number library here. The `+` and country code are the parts that
    /// typically carry meaning downstream.
    ///
    /// A national trunk `0` is deliberately **not** stripped, so a caller sending
    /// country code `44` with number `07700900123` yields `+4407700900123`. Dropping
    /// the zero is wrong for the countries that keep it (Italy, notably), and a
    /// separate country-code field implies callers send the national significant
    /// number rather than the dialling form.
    pub fn get_e123_phone_number(&self) -> Option<Secret<String>> {
        self.number
            .as_ref()
            .map(|number| number.peek().trim())
            .filter(|number| !number.is_empty())
            .map(|number| {
                // `+44`, `44` and `0044` all mean the same country; normalise to bare digits.
                let country_code = self
                    .country_code
                    .as_deref()
                    .map(str::trim)
                    .map(|code| code.trim_start_matches('+'))
                    .map(|code| code.strip_prefix("00").unwrap_or(code))
                    .filter(|code| !code.is_empty());
                Secret::new(match country_code {
                    Some(code) if !number.starts_with('+') => format!("+{code}{number}"),
                    // Already international, or no country to prefix — send as-is.
                    _ => number.to_owned(),
                })
            })
    }
}

#[derive(Debug, serde::Serialize, PartialEq, Eq, serde::Deserialize)]
pub struct RedirectionResponse {
    pub return_url_with_query_params: String,
}

#[derive(Debug, Default, PartialEq, serde::Deserialize, serde::Serialize, Clone)]
pub struct OrderDetailsWithAmount {
    /// Name of the product that is being purchased
    pub product_name: String,
    /// The quantity of the product to be purchased
    pub quantity: u16,
    /// the amount per quantity of product
    pub amount: MinorUnit,
    /// tax rate applicable to the product
    pub tax_rate: Option<f64>,
    /// total tax amount applicable to the product
    pub total_tax_amount: Option<MinorUnit>,
    // Does the order includes shipping
    pub requires_shipping: Option<bool>,
    /// The image URL of the product
    pub product_img_link: Option<String>,
    /// ID of the product that is being purchased
    pub product_id: Option<String>,
    /// Category of the product that is being purchased
    pub category: Option<String>,
    /// Sub category of the product that is being purchased
    pub sub_category: Option<String>,
    /// Brand of the product that is being purchased
    pub brand: Option<String>,
    /// Description for the item
    pub description: Option<String>,
    /// Unit of measure used for the item quantity.
    pub unit_of_measure: Option<String>,
    /// Type of the product that is being purchased
    pub product_type: Option<ProductType>,
    /// The tax code for the product
    pub product_tax_code: Option<String>,
    /// stock keeping unit of the product
    pub sku: Option<String>,
    /// universal product code of the product
    pub upc: Option<String>,
    /// commodity code of the product
    pub commodity_code: Option<String>,
    /// total amount of the product
    pub total_amount: Option<MinorUnit>,
    /// discount amount on the unit
    pub unit_discount_amount: Option<MinorUnit>,
    // discount name applied to this item
    pub discount_name: Option<String>,
    // discount percentage applied to this item
    pub discount_percentage: Option<f64>,
    // Discount type applied to this item
    pub discount_type: Option<String>,
    /// The image URL of the product
    pub product_link: Option<String>,
}

impl SerializableSecret for OrderDetailsWithAmount {}

impl OrderDetailsWithAmount {
    /// Product name (`name` on most connector line items).
    pub fn get_product_name(&self) -> String {
        self.product_name.clone()
    }

    /// Quantity of the product (`quantity` on most connector line items).
    pub fn get_quantity(&self) -> u16 {
        self.quantity
    }

    /// Merchant product reference (`reference_id` on most connector line items).
    pub fn get_product_id(&self) -> Result<String, Error> {
        self.product_id
            .clone()
            .ok_or_else(missing_field_err("order_details[].product_id"))
    }

    /// Stock keeping unit (`sku` on most connector line items).
    pub fn get_sku(&self) -> Result<String, Error> {
        self.sku
            .clone()
            .ok_or_else(missing_field_err("order_details[].sku"))
    }

    /// Line total: the explicit `total_amount` when present, else the unit `amount`.
    pub fn get_total_amount(&self) -> MinorUnit {
        self.total_amount.unwrap_or(self.amount)
    }

    /// Product type (`item_type`/`type` on most connector line items).
    pub fn get_product_type(&self) -> Result<ProductType, Error> {
        self.product_type
            .clone()
            .ok_or_else(missing_field_err("order_details[].product_type"))
    }

    /// Product page URL (`item_url` on most connector line items).
    pub fn get_optional_product_link(&self) -> Option<String> {
        self.product_link.clone()
    }

    /// Product image URL (`image_url` on most connector line items).
    pub fn get_optional_product_img_link(&self) -> Option<String> {
        self.product_img_link.clone()
    }

    /// Unit price (`amount` is per-quantity, `unit_price` on most connector line items).
    pub fn get_unit_amount(&self) -> MinorUnit {
        self.amount
    }

    /// Discount amount on the unit, in minor units (`discount_amount` on most connector
    /// line items).
    pub fn get_optional_unit_discount_amount(&self) -> Option<MinorUnit> {
        self.unit_discount_amount
    }

    /// Total tax amount for the line, in minor units (`tax_amount` on most connector
    /// line items).
    pub fn get_optional_total_tax_amount(&self) -> Option<MinorUnit> {
        self.total_tax_amount
    }

    /// Uses the enclosing payment's currency for legacy scalar line-item amounts.
    pub fn get_unit_money(&self, payment: &Money) -> Money {
        common_utils::types::Money::from_minor_unit(self.amount, payment.currency())
    }

    pub fn get_total_money(&self, payment: &Money) -> Option<Money> {
        self.total_amount
            .map(|amount| common_utils::types::Money::from_minor_unit(amount, payment.currency()))
    }

    pub fn get_total_tax_money(&self, payment: &Money) -> Option<Money> {
        self.total_tax_amount
            .map(|amount| common_utils::types::Money::from_minor_unit(amount, payment.currency()))
    }

    pub fn get_unit_discount_money(&self, payment: &Money) -> Option<Money> {
        self.unit_discount_amount
            .map(|amount| common_utils::types::Money::from_minor_unit(amount, payment.currency()))
    }
}
