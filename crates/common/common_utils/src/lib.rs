//! Common utilities for connector service

extern crate self as common_utils;

pub mod bytes_utils;
pub mod config_patch;
pub mod connector_response_masking;
pub mod crypto;
pub mod custom_serde;
pub mod errors;
pub mod ext_traits;
pub mod fp_utils;
pub mod id_type;
pub mod lineage;
pub mod macros;
pub mod metadata;
pub mod money;
pub mod new_types;
pub mod pii;
pub mod request;
pub mod request_metrics;
#[cfg(feature = "superposition")]
pub mod superposition_config;
#[cfg(feature = "deja")]
pub mod synth_shape;
pub mod types;
// Re-export commonly used items
pub use errors::{CustomResult, EventPublisherError, ParsingError, ValidationError};
#[cfg(feature = "kafka")]
pub use event_publisher::init_event_publisher;
pub use events::emit_event_with_config;

#[cfg(not(feature = "kafka"))]
pub fn init_event_publisher(_config: &events::EventConfig) {}

pub use global_id::{CellId, GlobalPaymentId};
pub use id_type::{CustomerId, MerchantId};
pub use pii::{Email, SecretSerdeValue};
pub use request::{Method, Request, RequestContent};
#[cfg(feature = "superposition")]
pub use superposition_config::{
    get_optional_nonempty_string, get_string, SuperpositionConfig, SuperpositionConfigError,
};
pub use types::{
    AmountConvertor, ConnectorMinorUnit, ConnectorMinorUnitForConnector, FloatMajorUnit,
    FloatMajorUnitForConnector, MinorUnit, MinorUnitForConnector, Money, StringMajorUnit,
    StringMajorUnitForConnector, StringMajorUnitWithTwoDecimals,
    StringMajorUnitWithTwoDecimalsForConnector, StringMinorUnit, StringTwoDecimalUnit,
    StringTwoDecimalUnitForConnector,
};
pub mod connector_request_kafka;
pub mod events;
pub mod global_id;

pub mod consts;
#[cfg(feature = "kafka")]
pub mod event_publisher;

fn generate_ref_id_with_default_length<const MAX_LENGTH: u8, const MIN_LENGTH: u8>(
    prefix: &str,
) -> id_type::LengthId<MAX_LENGTH, MIN_LENGTH> {
    id_type::LengthId::<MAX_LENGTH, MIN_LENGTH>::new(prefix)
}

/// Generate a time-ordered (time-sortable) unique identifier using the current time
#[inline]
#[cfg_attr(feature = "deja", track_caller)]
#[cfg_attr(
    feature = "deja",
    deja::id(
        component = "common_utils",
        operation = "generate_time_ordered_id",
        codec = SerdeCodec,
        on_miss = format!("{prefix}_{}", synth_shape::uuid(&__deja_miss).replace('-', "")),
    )
)]
pub fn generate_time_ordered_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::now_v7().as_simple())
}

pub mod date_time {
    #[cfg(feature = "async_ext")]
    use std::time::Instant;
    use std::{marker::PhantomData, num::NonZeroU8};

    use hyperswitch_masking::{Deserialize, Serialize};
    use time::{
        format_description::{
            well_known::iso8601::{Config, EncodedConfig, Iso8601, TimePrecision},
            BorrowedFormatItem,
        },
        OffsetDateTime, PrimitiveDateTime,
    };

    /// Enum to represent date formats
    #[derive(Debug)]
    pub enum DateFormat {
        /// Format the date in 20191105081132 format
        YYYYMMDDHHmmss,
        /// Format the date in 20191105 format
        YYYYMMDD,
        /// Format the date in 201911050811 format
        YYYYMMDDHHmm,
        /// Format the date in 05112019081132 format
        DDMMYYYYHHmmss,
        /// Format the date in 11/05/2019 format
        MMDDYYYY,
    }

    /// Create a new [`PrimitiveDateTime`] with the current date and time in UTC.
    #[cfg_attr(feature = "deja", track_caller)]
    #[cfg_attr(
        feature = "deja",
        deja::time(
            component = "common_utils",
            operation = "date_time::now",
            codec = SerdeCodec,
            on_miss = {
                let synthetic = crate::synth_shape::instant(&__deja_miss);
                PrimitiveDateTime::new(synthetic.date(), synthetic.time())
            },
        )
    )]
    pub fn now() -> PrimitiveDateTime {
        let utc_date_time = OffsetDateTime::now_utc();
        PrimitiveDateTime::new(utc_date_time.date(), utc_date_time.time())
    }

    /// Convert from OffsetDateTime to PrimitiveDateTime
    pub fn convert_to_pdt(offset_time: OffsetDateTime) -> PrimitiveDateTime {
        PrimitiveDateTime::new(offset_time.date(), offset_time.time())
    }

    /// Return the UNIX timestamp of the current date and time in UTC
    #[cfg_attr(feature = "deja", track_caller)]
    #[cfg_attr(
        feature = "deja",
        deja::time(
            component = "common_utils",
            operation = "date_time::now_unix_timestamp",
            codec = SerdeCodec,
            on_miss = deja::synth::monotonic(&__deja_miss, 0, 1),
        )
    )]
    pub fn now_unix_timestamp() -> i64 {
        OffsetDateTime::now_utc().unix_timestamp()
    }

    /// Return the UNIX timestamp of the current date and time in UTC, in milliseconds.
    ///
    /// Derived from [`now`] the same way `date_as_yyyymmddthhmmssmmmz` is, so every
    /// wall-clock read in the codebase flows through one function — one clock source,
    /// no second one to drift from it.
    pub fn now_unix_millis() -> i64 {
        i64::try_from(now().assume_utc().unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
    }

    /// Return the UNIX timestamp of the current date and time in UTC, in microseconds.
    ///
    /// Derived from [`now`] like [`now_unix_millis`]. Returned unsaturated so a caller that
    /// needs a narrower integer decides how an out-of-range value fails.
    pub fn now_unix_micros() -> i128 {
        now().assume_utc().unix_timestamp_nanos() / 1_000
    }

    /// Calculate execution time for a async block in milliseconds
    #[cfg(feature = "async_ext")]
    pub async fn time_it<T, Fut: futures::Future<Output = T>, F: FnOnce() -> Fut>(
        block: F,
    ) -> (T, f64) {
        let start = Instant::now();
        let result = block().await;
        (result, start.elapsed().as_secs_f64() * 1000f64)
    }

    /// Return the given date and time in UTC with the given format Eg: format: YYYYMMDDHHmmss Eg: 20191105081132
    pub fn format_date(
        date: PrimitiveDateTime,
        format: DateFormat,
    ) -> Result<String, time::error::Format> {
        let format = <&[BorrowedFormatItem<'_>]>::from(format);
        date.format(&format)
    }

    /// Return the current date and time in UTC with the format [year]-[month]-[day]T[hour]:[minute]:[second].mmmZ Eg: 2023-02-15T13:33:18.898Z
    pub fn date_as_yyyymmddthhmmssmmmz() -> Result<String, time::error::Format> {
        const ISO_CONFIG: EncodedConfig = Config::DEFAULT
            .set_time_precision(TimePrecision::Second {
                decimal_digits: NonZeroU8::new(3),
            })
            .encode();
        now().assume_utc().format(&Iso8601::<ISO_CONFIG>)
    }

    impl From<DateFormat> for &[BorrowedFormatItem<'_>] {
        fn from(format: DateFormat) -> Self {
            match format {
                DateFormat::YYYYMMDDHHmmss => time::macros::format_description!("[year repr:full][month padding:zero repr:numerical][day padding:zero][hour padding:zero repr:24][minute padding:zero][second padding:zero]"),
                DateFormat::YYYYMMDD => time::macros::format_description!("[year repr:full][month padding:zero repr:numerical][day padding:zero]"),
                DateFormat::YYYYMMDDHHmm => time::macros::format_description!("[year repr:full][month padding:zero repr:numerical][day padding:zero][hour padding:zero repr:24][minute padding:zero]"),
                DateFormat::DDMMYYYYHHmmss => time::macros::format_description!("[day padding:zero][month padding:zero repr:numerical][year repr:full][hour padding:zero repr:24][minute padding:zero][second padding:zero]"),
                DateFormat::MMDDYYYY => time::macros::format_description!("[month padding:zero repr:numerical]/[day padding:zero]/[year repr:full]"),
            }
        }
    }

    /// Format the date in 05112019 format
    #[derive(Debug, Clone)]
    pub struct DDMMYYYY;
    /// Format the date in 20191105 format
    #[derive(Debug, Clone)]
    pub struct YYYYMMDD;
    /// Format the date in 20191105081132 format
    #[derive(Debug, Clone)]
    pub struct YYYYMMDDHHmmss;

    /// To serialize the date in Dateformats like YYYYMMDDHHmmss, YYYYMMDD, DDMMYYYY
    #[derive(Debug, Deserialize, Clone)]
    pub struct DateTime<T: TimeStrategy> {
        inner: PhantomData<T>,
        value: PrimitiveDateTime,
    }

    impl<T: TimeStrategy> From<PrimitiveDateTime> for DateTime<T> {
        fn from(value: PrimitiveDateTime) -> Self {
            Self {
                inner: PhantomData,
                value,
            }
        }
    }

    /// Time strategy for the Date, Eg: YYYYMMDDHHmmss, YYYYMMDD, DDMMYYYY
    pub trait TimeStrategy {
        /// Stringify the date as per the Time strategy
        fn fmt(input: &PrimitiveDateTime, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
    }

    impl<T: TimeStrategy> Serialize for DateTime<T> {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: serde::Serializer,
        {
            serializer.collect_str(self)
        }
    }

    impl<T: TimeStrategy> std::fmt::Display for DateTime<T> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            T::fmt(&self.value, f)
        }
    }

    impl TimeStrategy for DDMMYYYY {
        fn fmt(input: &PrimitiveDateTime, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let year = input.year();
            #[allow(clippy::as_conversions)]
            let month = input.month() as u8;
            let day = input.day();
            let output = format!("{day:02}{month:02}{year}");
            f.write_str(&output)
        }
    }

    impl TimeStrategy for YYYYMMDD {
        fn fmt(input: &PrimitiveDateTime, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let year = input.year();
            #[allow(clippy::as_conversions)]
            let month: u8 = input.month() as u8;
            let day = input.day();
            let output = format!("{year}{month:02}{day:02}");
            f.write_str(&output)
        }
    }

    impl TimeStrategy for YYYYMMDDHHmmss {
        fn fmt(input: &PrimitiveDateTime, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let year = input.year();
            #[allow(clippy::as_conversions)]
            let month = input.month() as u8;
            let day = input.day();
            let hour = input.hour();
            let minute = input.minute();
            let second = input.second();
            let output = format!("{year}{month:02}{day:02}{hour:02}{minute:02}{second:02}");
            f.write_str(&output)
        }
    }
}

/// Proves the shared `vault-transform-proto` library links and its generated
/// types are usable from UCS, including that a `key` field resolves to the same
/// `hyperswitch_masking::Secret<String>` this crate uses (the proto maps its
/// `SecretString` onto that type at codegen, so key material is never a bare
/// `String`). This is the first consumer of the library in UCS.
#[cfg(test)]
mod vault_transform_proto_integration {
    use hyperswitch_masking::Secret;
    use vault_transform_proto::{
        proxy_transform_instruction::Instruction, EncryptStep, ProxyEncoding, ProxyEncryptScheme,
        ProxyTransformInstruction, ProxyTransformation,
    };

    #[test]
    fn generated_types_link_and_key_is_secret() {
        let key: Secret<String> = Secret::new("public-key".to_owned());
        let transformation = ProxyTransformation {
            steps: vec![ProxyTransformInstruction {
                instruction: Some(Instruction::Encrypt(EncryptStep {
                    field: "/source/encryptionData/encryptionBlock".to_owned(),
                    scheme: ProxyEncryptScheme::RsaOaepSha256 as i32,
                    key: Some(key),
                    encoding: ProxyEncoding::Base64 as i32,
                })),
            }],
        };

        assert_eq!(transformation.steps.len(), 1);
        assert_eq!(ProxyEncryptScheme::RsaOaepSha256 as i32, 1);
    }
}
