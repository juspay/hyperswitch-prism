//! Money types and amount converters.

use std::{
    fmt::Display,
    iter::Sum,
    ops::{Add, Mul, Sub},
    str::FromStr,
};

use common_enums::enums;
use error_stack::ResultExt;
use rust_decimal::{
    prelude::{FromPrimitive, ToPrimitive},
    Decimal,
};
use utoipa::ToSchema;

use crate::errors::ParsingError;

/// Amount convertor trait for connector
pub trait AmountConvertor: Send {
    /// Output type for the connector
    type Output;
    /// Converts domain money into the connector's amount representation.
    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>>;

    /// Converts a connector amount into domain money with the supplied currency.
    fn convert_back(
        &self,
        amount: Self::Output,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>>;
}

/// Connector required amount type
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct StringMinorUnitForConnector;

impl AmountConvertor for StringMinorUnitForConnector {
    type Output = StringMinorUnit;
    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        money.amount.to_minor_unit_as_string()
    }

    fn convert_back(
        &self,
        amount: Self::Output,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money::from_minor_unit(
            amount.to_minor_unit_as_i64()?,
            currency,
        ))
    }
}

/// Core required conversion type
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq)]
pub struct StringMajorUnitForCore;
impl AmountConvertor for StringMajorUnitForCore {
    type Output = StringMajorUnit;
    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        money.amount.to_major_unit_as_string(money.currency)
    }

    fn convert_back(
        &self,
        amount: StringMajorUnit,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money::from_minor_unit(
            amount.to_minor_unit_as_i64(currency)?,
            currency,
        ))
    }
}

/// Connector required amount type
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq)]
pub struct StringMajorUnitForConnector;

impl AmountConvertor for StringMajorUnitForConnector {
    type Output = StringMajorUnit;
    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        money.amount.to_major_unit_as_string(money.currency)
    }

    fn convert_back(
        &self,
        amount: StringMajorUnit,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money::from_minor_unit(
            amount.to_minor_unit_as_i64(currency)?,
            currency,
        ))
    }
}

/// Connector required amount type
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq)]
pub struct FloatMajorUnitForConnector;

impl AmountConvertor for FloatMajorUnitForConnector {
    type Output = FloatMajorUnit;
    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        money.amount.to_major_unit_as_f64(money.currency)
    }
    fn convert_back(
        &self,
        amount: FloatMajorUnit,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money::from_minor_unit(
            amount.to_minor_unit_as_i64(currency)?,
            currency,
        ))
    }
}

/// Connector required amount type
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq)]
pub struct MinorUnitForConnector;

impl AmountConvertor for MinorUnitForConnector {
    type Output = MinorUnit;
    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        Ok(money.amount)
    }
    fn convert_back(
        &self,
        amount: MinorUnit,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money::from_minor_unit(amount, currency))
    }
}

/// Converts domain minor units to and from connector-side integer minor units.
///
/// Both representations use the currency's minor denomination, so this converter
/// preserves the integer value without applying a currency scale.
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct ConnectorMinorUnitForConnector;

impl AmountConvertor for ConnectorMinorUnitForConnector {
    type Output = ConnectorMinorUnit;

    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        Ok(ConnectorMinorUnit(money.amount.get_amount_as_i64()))
    }

    fn convert_back(
        &self,
        amount: Self::Output,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money::from_minor_unit(
            MinorUnit::new(amount.get_amount_as_i64()),
            currency,
        ))
    }
}

/// How a connector writes amounts of each currency in minor units. The defaults follow core
/// (`Currency::number_of_digits_after_decimal_point`), so a connector overrides only the currencies
/// it writes differently
pub trait ConnectorCurrencyDecimals {
    /// Digits after the decimal point in the connector's minor-unit amounts of `currency`
    fn number_of_digits_after_decimal_point(
        &self,
        currency: enums::Currency,
    ) -> Result<u8, enums::CurrencyError> {
        currency.number_of_digits_after_decimal_point()
    }

    /// Whether the connector accepts only whole units of `currency` (no fractional amount)
    fn is_whole_units_only(&self, _currency: enums::Currency) -> bool {
        false
    }
}

/// Connector required amount in minor units, written with the decimal digits of the connector's
/// `ConnectorCurrencyDecimals` and rejecting fractional amounts where it accepts only whole units
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MinorUnitInConnectorDecimals<T>(T);

impl<T> MinorUnitInConnectorDecimals<T> {
    /// Convertor applying the currency decimals of `decimals`
    pub const fn new(decimals: T) -> Self {
        Self(decimals)
    }

    /// Rewrites `amount` from `from_digits` to `to_digits` digits after the decimal point
    fn rescale(
        amount: MinorUnit,
        from_digits: u8,
        to_digits: u8,
    ) -> Result<MinorUnit, error_stack::Report<ParsingError>> {
        let factor = 10_i64
            .checked_pow(u32::from(from_digits.abs_diff(to_digits)))
            .ok_or(ParsingError::IntegerOverflow)?;
        if to_digits >= from_digits {
            amount
                .0
                .checked_mul(factor)
                .map(MinorUnit)
                .ok_or_else(|| error_stack::report!(ParsingError::IntegerOverflow))
        } else if amount.0.checked_rem(factor) == Some(0) {
            amount
                .0
                .checked_div(factor)
                .map(MinorUnit)
                .ok_or_else(|| error_stack::report!(ParsingError::IntegerOverflow))
        } else {
            Err(error_stack::report!(
                ParsingError::FractionalAmountNotSupported
            ))
        }
    }
}

impl<T: ConnectorCurrencyDecimals> MinorUnitInConnectorDecimals<T> {
    /// Core and connector digits after the decimal point for `currency`
    fn digits(
        &self,
        currency: enums::Currency,
    ) -> Result<(u8, u8), error_stack::Report<ParsingError>> {
        let to_parsing_error =
            |_| ParsingError::StructParseFailure("currency decimal configuration");
        let core = currency
            .number_of_digits_after_decimal_point()
            .map_err(to_parsing_error)?;
        let connector = self
            .0
            .number_of_digits_after_decimal_point(currency)
            .map_err(to_parsing_error)?;
        Ok((core, connector))
    }

    /// Converts a core amount of `currency` that does not come as `Money` (such as L2/L3 or split
    /// payment amounts) to the connector's amount
    pub fn convert_minor_unit(
        &self,
        amount: MinorUnit,
        currency: enums::Currency,
    ) -> Result<MinorUnit, error_stack::Report<ParsingError>> {
        let (core_digits, connector_digits) = self.digits(currency)?;
        if self.0.is_whole_units_only(currency) {
            // Dropping the decimals fails if there are any
            Self::rescale(amount, core_digits, 0)?;
        }
        Self::rescale(amount, core_digits, connector_digits)
    }
}

impl<T: ConnectorCurrencyDecimals + Send> AmountConvertor for MinorUnitInConnectorDecimals<T> {
    type Output = MinorUnit;

    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        self.convert_minor_unit(money.amount, money.currency)
    }

    fn convert_back(
        &self,
        amount: MinorUnit,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        let (core_digits, connector_digits) = self.digits(currency)?;
        Ok(Money::from_minor_unit(
            Self::rescale(amount, connector_digits, core_digits)?,
            currency,
        ))
    }
}

/// This Unit struct represents MinorUnit in which core amount works
#[derive(
    Default,
    Debug,
    serde::Deserialize,
    serde::Serialize,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    ToSchema,
    PartialOrd,
)]

pub struct MinorUnit(pub i64);

impl MinorUnit {
    /// gets amount as i64 value will be removed in future
    pub fn get_amount_as_i64(self) -> i64 {
        self.0
    }

    /// forms a new minor default unit i.e zero
    pub fn zero() -> Self {
        Self(0)
    }

    /// forms a new minor unit from amount
    pub fn new(value: i64) -> Self {
        Self(value)
    }

    /// checks if the amount is greater than the given value
    pub fn is_greater_than(&self, value: i64) -> bool {
        self.get_amount_as_i64() > value
    }

    /// Convert the amount to its major denomination based on Currency and return String
    /// This method now validates currency support and will error for unsupported currencies.
    /// Paypal Connector accepts Zero and Two decimal currency but not three decimal and it should be updated as required for 3 decimal currencies.
    /// Paypal Ref - https://developer.paypal.com/docs/reports/reference/paypal-supported-currencies/
    fn to_major_unit_as_string(
        self,
        currency: enums::Currency,
    ) -> Result<StringMajorUnit, error_stack::Report<ParsingError>> {
        let amount_f64 = self.to_major_unit_as_f64(currency)?;
        let decimal_places = currency
            .number_of_digits_after_decimal_point()
            .change_context(ParsingError::StructParseFailure(
                "currency decimal configuration",
            ))?;

        let amount_string = match decimal_places {
            0 => amount_f64.0.to_string(),
            3 => format!("{:.3}", amount_f64.0),
            4 => format!("{:.4}", amount_f64.0),
            _ => format!("{:.2}", amount_f64.0),
        };
        Ok(StringMajorUnit::new(amount_string))
    }

    /// Convert the amount to its major denomination based on Currency and return f64
    /// This method now validates currency support and will error for unsupported currencies.
    fn to_major_unit_as_f64(
        self,
        currency: enums::Currency,
    ) -> Result<FloatMajorUnit, error_stack::Report<ParsingError>> {
        let amount_decimal =
            Decimal::from_i64(self.0).ok_or(ParsingError::I64ToDecimalConversionFailure)?;

        let decimal_places = currency
            .number_of_digits_after_decimal_point()
            .change_context(ParsingError::StructParseFailure(
                "currency decimal configuration",
            ))?;

        let amount = if decimal_places == 0 {
            amount_decimal
        } else if decimal_places == 3 {
            amount_decimal / Decimal::from(1000)
        } else if decimal_places == 4 {
            amount_decimal / Decimal::from(10000)
        } else {
            amount_decimal / Decimal::from(100) // 2 decimal places
        };

        let amount_f64 = amount
            .to_f64()
            .ok_or(ParsingError::FloatToDecimalConversionFailure)?;
        Ok(FloatMajorUnit::new(amount_f64))
    }

    ///Convert minor unit to string minor unit
    fn to_minor_unit_as_string(self) -> Result<StringMinorUnit, error_stack::Report<ParsingError>> {
        Ok(StringMinorUnit::new(self.0.to_string()))
    }
}

impl Display for MinorUnit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Add for MinorUnit {
    type Output = Self;
    fn add(self, a2: Self) -> Self {
        Self(self.0 + a2.0)
    }
}

impl Sub for MinorUnit {
    type Output = Self;
    fn sub(self, a2: Self) -> Self {
        Self(self.0 - a2.0)
    }
}

impl Mul<u16> for MinorUnit {
    type Output = Self;

    fn mul(self, a2: u16) -> Self::Output {
        Self(self.0 * i64::from(a2))
    }
}

impl Sum for MinorUnit {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self(0), |a, b| a + b)
    }
}

/// An integer minor-unit amount carried by a connector request or response.
///
/// This is distinct from domain [`MinorUnit`]. Use
/// [`ConnectorMinorUnitForConnector`] to cross the conversion boundary. Its wire
/// representation remains a signed 64-bit integer.
#[derive(
    Default,
    Debug,
    serde::Deserialize,
    serde::Serialize,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    ToSchema,
    PartialOrd,
)]
pub struct ConnectorMinorUnit(i64);

impl ConnectorMinorUnit {
    /// Returns the integer minor-unit value for a connector payload.
    pub fn get_amount_as_i64(self) -> i64 {
        self.0
    }

    /// Creates a zero connector amount.
    pub fn zero() -> Self {
        Self(0)
    }
}

impl Display for ConnectorMinorUnit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Connector specific types to send
#[derive(
    Default,
    Debug,
    serde::Deserialize,
    serde::Serialize,
    Clone,
    PartialEq,
    Eq,
    Hash,
    ToSchema,
    PartialOrd,
)]

pub struct StringMinorUnit(String);

impl StringMinorUnit {
    /// forms a new minor unit in string from amount
    fn new(value: String) -> Self {
        Self(value)
    }

    /// converts to minor unit i64 from minor unit string value
    fn to_minor_unit_as_i64(&self) -> Result<MinorUnit, error_stack::Report<ParsingError>> {
        let amount_string = &self.0;
        let amount_decimal = Decimal::from_str(amount_string).map_err(|e| {
            ParsingError::StringToDecimalConversionFailure {
                error: e.to_string(),
            }
        })?;
        let amount_i64 = amount_decimal
            .to_i64()
            .ok_or(ParsingError::DecimalToI64ConversionFailure)?;
        Ok(MinorUnit::new(amount_i64))
    }
}

impl Display for StringMinorUnit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Connector specific types to send
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq)]
pub struct FloatMajorUnit(pub f64);

impl FloatMajorUnit {
    /// forms a new major unit from amount
    fn new(value: f64) -> Self {
        Self(value)
    }

    /// forms a new major unit with zero amount
    pub fn zero() -> Self {
        Self(0.0)
    }

    /// converts to minor unit as i64 from FloatMajorUnit
    fn to_minor_unit_as_i64(
        self,
        currency: enums::Currency,
    ) -> Result<MinorUnit, error_stack::Report<ParsingError>> {
        let amount_decimal =
            Decimal::from_f64(self.0).ok_or(ParsingError::FloatToDecimalConversionFailure)?;

        let amount = amount_decimal * Decimal::from(currency_scale(currency)?);

        let amount_i64 = amount
            .to_i64()
            .ok_or(ParsingError::DecimalToI64ConversionFailure)?;
        Ok(MinorUnit::new(amount_i64))
    }
}

/// Connector specific types to send
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, PartialEq, Eq)]
pub struct StringMajorUnit(String);

impl crate::crypto::SignatureValue for StringMajorUnit {
    fn update_signature(&self, update: &mut dyn FnMut(&[u8])) {
        update(self.0.as_bytes());
    }
}

impl StringMajorUnit {
    /// forms a new major unit from amount
    fn new(value: String) -> Self {
        Self(value)
    }

    /// Converts to minor unit as i64 from StringMajorUnit
    fn to_minor_unit_as_i64(
        &self,
        currency: enums::Currency,
    ) -> Result<MinorUnit, error_stack::Report<ParsingError>> {
        let amount_decimal = Decimal::from_str(&self.0).map_err(|e| {
            ParsingError::StringToDecimalConversionFailure {
                error: e.to_string(),
            }
        })?;

        let amount = amount_decimal * Decimal::from(currency_scale(currency)?);
        let amount_i64 = amount
            .to_i64()
            .ok_or(ParsingError::DecimalToI64ConversionFailure)?;
        Ok(MinorUnit::new(amount_i64))
    }
    /// forms a new StringMajorUnit default unit i.e zero
    pub fn zero() -> Self {
        Self("0".to_string())
    }
    /// Get string amount from struct to be removed in future
    pub fn get_amount_as_string(&self) -> String {
        self.0.clone()
    }
}

/// The number of implied decimals [`StringTwoDecimalUnit`] always carries.
const TWO_DECIMAL_EXPONENT: u32 = 2;

/// `10^exponent` for a currency's own ISO 4217 exponent (0, 2, 3 or 4). Errors for a
/// currency with no decimal configuration rather than assuming two.
fn currency_scale(currency: enums::Currency) -> Result<i128, error_stack::Report<ParsingError>> {
    let exponent = currency
        .number_of_digits_after_decimal_point()
        .change_context(ParsingError::StructParseFailure(
            "currency decimal configuration",
        ))?;
    Ok(10_i128.pow(u32::from(exponent)))
}

/// An amount fixed at **exactly two** implied decimal places, whatever the currency's own
/// ISO 4217 exponent is.
///
/// The major amount rendered with two decimal places and the decimal point dropped, i.e.
/// `minor * 100 / 10^currency_exponent`. The scale is two for **every** currency,
/// including zero-exponent ones: USD 1234 and JPY 1234 serialize as `"1234"` and
/// `"123400"` respectively.
///
/// Use this for gateways that fix the scale of the amount field instead of taking the
/// currency's own exponent. Field constraints that belong to a particular gateway rather
/// than to the encoding — a maximum length, or a refusal to send a negative — are not
/// applied here; call [`Self::validate_max_len`] and [`Self::validate_unsigned`] at the
/// point of use so each connector's own rules stay visible in its transformer.
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, PartialEq, Eq)]
pub struct StringTwoDecimalUnit(String);

impl StringTwoDecimalUnit {
    /// forms a new implied-decimal unit from amount
    fn new(value: String) -> Self {
        Self(value)
    }

    /// Get the wire string.
    pub fn get_amount_as_string(&self) -> &str {
        &self.0
    }

    /// Reject a negative amount, for gateways whose amount field is unsigned.
    pub fn validate_unsigned(
        self,
        field_name: &'static str,
    ) -> Result<Self, error_stack::Report<ParsingError>> {
        if self.0.starts_with('-') {
            return Err(
                error_stack::report!(ParsingError::StructParseFailure(field_name))
                    .attach_printable(format!("{field_name}: `{}` is negative", self.0)),
            );
        }
        Ok(self)
    }

    /// Reject an amount longer than the gateway's field width.
    pub fn validate_max_len(
        self,
        max_len: usize,
        field_name: &'static str,
    ) -> Result<Self, error_stack::Report<ParsingError>> {
        if self.0.len() > max_len {
            return Err(
                error_stack::report!(ParsingError::StructParseFailure(field_name))
                    .attach_printable(format!(
                        "{field_name}: `{}` exceeds the {max_len}-character maximum",
                        self.0
                    )),
            );
        }
        Ok(self)
    }

    /// Converts to minor unit as i64 from StringTwoDecimalUnit
    fn to_minor_unit_as_i64(
        &self,
        currency: enums::Currency,
    ) -> Result<MinorUnit, error_stack::Report<ParsingError>> {
        let wire = self.0.parse::<i128>().map_err(|_| {
            error_stack::report!(ParsingError::StructParseFailure("two-decimal amount"))
                .attach_printable(format!("`{}` is not an integer", self.0))
        })?;

        let scaled = wire * currency_scale(currency)?;
        let divisor = 10_i128.pow(TWO_DECIMAL_EXPONENT);
        if scaled % divisor != 0 {
            return Err(error_stack::report!(ParsingError::StructParseFailure(
                "two-decimal amount"
            ))
            .attach_printable(format!(
                "`{wire}` is not a whole number of {currency:?} minor units"
            )));
        }

        let minor = i64::try_from(scaled / divisor)
            .map_err(|_| ParsingError::DecimalToI64ConversionFailure)?;
        Ok(MinorUnit::new(minor))
    }
}

/// Connector required amount type
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq)]
pub struct StringTwoDecimalUnitForConnector;

impl AmountConvertor for StringTwoDecimalUnitForConnector {
    type Output = StringTwoDecimalUnit;

    /// `wire = minor * 100 / 10^currency_exponent`, kept in `i128` so there is neither a
    /// float hop nor an intermediate decimal string to re-parse.
    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        let minor = i128::from(money.amount.get_amount_as_i64());
        let currency = money.currency;
        let scale = currency_scale(currency)?;
        let scaled = minor * 10_i128.pow(TWO_DECIMAL_EXPONENT);
        // A currency with more than two decimals cannot always be expressed with two
        // implied ones, so refuse rather than silently dropping the sub-unit digits.
        // Unlike a length or sign limit this is intrinsic to the encoding, so no caller
        // can meaningfully opt out of it.
        if scaled % scale != 0 {
            return Err(error_stack::report!(ParsingError::StructParseFailure(
                "two-decimal amount"
            ))
            .attach_printable(format!(
                "{currency:?} minor amount {minor} has non-zero digits below the two \
                 decimals this format can represent"
            )));
        }
        Ok(StringTwoDecimalUnit::new((scaled / scale).to_string()))
    }

    fn convert_back(
        &self,
        amount: Self::Output,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money::from_minor_unit(
            amount.to_minor_unit_as_i64(currency)?,
            currency,
        ))
    }
}

/// Domain amount and currency. Other crates can read these fields through methods,
/// but cannot build or mutate this value with a struct literal.
///
/// ```compile_fail
/// use ucs_common_utils::types::Money;
/// let _ = Money { amount: Default::default(), currency: Default::default() };
/// ```
#[derive(Debug, serde::Deserialize, serde::Serialize, Clone, PartialEq, Eq, Hash, ToSchema)]
pub struct Money {
    amount: MinorUnit,
    currency: enums::Currency,
}

impl Money {
    /// Raw construction for domain mapping and legacy ingress only.
    /// Connector code must receive Money or use a response converter instead.
    pub fn from_minor_unit(amount: MinorUnit, currency: enums::Currency) -> Self {
        Self { amount, currency }
    }

    /// Creates a zero amount in the supplied currency.
    pub fn zero(currency: enums::Currency) -> Self {
        Self::from_minor_unit(MinorUnit::zero(), currency)
    }

    /// Creates one minor unit, not one major currency unit.
    pub fn one_minor_unit(currency: enums::Currency) -> Self {
        Self::from_minor_unit(MinorUnit::new(1), currency)
    }

    pub fn amount(&self) -> MinorUnit {
        self.amount
    }

    pub fn currency(&self) -> enums::Currency {
        self.currency
    }
}

/// A major-unit amount with exactly two decimal places and a literal decimal point,
/// whatever the currency's own ISO 4217 exponent is (for example, `"52.40"`).
///
/// Use this when the exact formatted string has semantic meaning, such as when it is
/// included in a connector signature. Unlike [`crate::types::StringTwoDecimalUnit`], this does not
/// drop the decimal point.
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, PartialEq, Eq)]
pub struct StringMajorUnitWithTwoDecimals(String);

fn parse_major_unit_with_two_decimals(
    amount: &str,
) -> Result<i128, error_stack::Report<ParsingError>> {
    let malformed = || {
        error_stack::report!(ParsingError::StructParseFailure(
            "major-unit amount with two decimals"
        ))
        .attach_printable(format!("`{amount}` is not in major-with-2-decimals form"))
    };
    let (sign, digits) = match amount.strip_prefix('-') {
        Some(rest) => (-1_i128, rest),
        None => (1_i128, amount),
    };
    let (whole, fraction) = digits.split_once('.').ok_or_else(malformed)?;
    let is_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !is_digits(whole) || !is_digits(fraction) || fraction.len() != 2 {
        return Err(malformed());
    }
    let whole: i128 = whole.parse().map_err(|_| malformed())?;
    let fraction: i128 = fraction.parse().map_err(|_| malformed())?;
    whole
        .checked_mul(100)
        .and_then(|minor| minor.checked_add(fraction))
        .and_then(|minor| minor.checked_mul(sign))
        .ok_or_else(malformed)
}

impl StringMajorUnitWithTwoDecimals {
    /// Borrow the exact decimal representation without converting through a float.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn new(value: String) -> Self {
        Self(value)
    }

    /// Reject a negative amount for gateways whose amount field is unsigned.
    pub fn validate_unsigned(
        self,
        field_name: &'static str,
    ) -> Result<Self, error_stack::Report<ParsingError>> {
        if self.0.starts_with('-') {
            return Err(
                error_stack::report!(ParsingError::StructParseFailure(field_name))
                    .attach_printable(format!("{field_name}: `{}` is negative", self.0)),
            );
        }
        Ok(self)
    }

    fn to_minor_unit_as_i64(
        &self,
        currency: enums::Currency,
    ) -> Result<MinorUnit, error_stack::Report<ParsingError>> {
        let wire = parse_major_unit_with_two_decimals(&self.0)?;
        let scaled = wire
            .checked_mul(currency_scale(currency)?)
            .ok_or(ParsingError::DecimalToI64ConversionFailure)?;
        if scaled % 100 != 0 {
            return Err(error_stack::report!(ParsingError::StructParseFailure(
                "major-unit amount with two decimals"
            ))
            .attach_printable(format!(
                "`{}` is not a whole number of {currency:?} minor units",
                self.0
            )));
        }
        let minor =
            i64::try_from(scaled / 100).map_err(|_| ParsingError::DecimalToI64ConversionFailure)?;
        Ok(MinorUnit::new(minor))
    }
}

impl FromStr for StringMajorUnitWithTwoDecimals {
    type Err = error_stack::Report<ParsingError>;

    fn from_str(amount: &str) -> Result<Self, Self::Err> {
        parse_major_unit_with_two_decimals(amount)?;
        Ok(Self::new(amount.to_string()))
    }
}

/// Converts domain money to and from a major-unit string with exactly two decimals.
#[derive(Default, Debug, serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq)]
pub struct StringMajorUnitWithTwoDecimalsForConnector;

impl AmountConvertor for StringMajorUnitWithTwoDecimalsForConnector {
    type Output = StringMajorUnitWithTwoDecimals;

    fn convert(&self, money: &Money) -> Result<Self::Output, error_stack::Report<ParsingError>> {
        let minor = i128::from(money.amount.get_amount_as_i64());
        let currency = money.currency;
        let scale = currency_scale(currency)?;
        let scaled = minor
            .checked_mul(10_i128.pow(TWO_DECIMAL_EXPONENT))
            .ok_or(ParsingError::DecimalToI64ConversionFailure)?;
        if scaled % scale != 0 {
            return Err(error_stack::report!(ParsingError::StructParseFailure(
                "major-unit amount with two decimals"
            ))
            .attach_printable(format!(
                "{currency:?} minor amount {minor} has non-zero digits below the two decimals \
                 this format can represent"
            )));
        }
        let wire = scaled / scale;
        let (sign, absolute) = if wire < 0 {
            ("-", wire.abs())
        } else {
            ("", wire)
        };
        Ok(StringMajorUnitWithTwoDecimals::new(format!(
            "{sign}{}.{:02}",
            absolute / 100,
            absolute % 100
        )))
    }

    fn convert_back(
        &self,
        amount: Self::Output,
        currency: enums::Currency,
    ) -> Result<Money, error_stack::Report<ParsingError>> {
        Ok(Money {
            amount: amount.to_minor_unit_as_i64(currency)?,
            currency,
        })
    }
}

impl crate::crypto::SignatureValue for StringMajorUnitWithTwoDecimals {
    fn update_signature(&self, update: &mut dyn FnMut(&[u8])) {
        update(self.0.as_bytes());
    }
}

#[cfg(test)]
mod test;
