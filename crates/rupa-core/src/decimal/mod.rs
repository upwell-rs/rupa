//! Exact decimals that keep their precision and scale in their type.

mod supported;

/// The decimal crate [`Decimal`] wraps, for its own API.
pub use rust_decimal;

use std::borrow::Cow;
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

use serde::de::{Deserialize, Deserializer, Error as _};
use serde::{Serialize, Serializer};

use crate::error::DecodeError;
use crate::schema::ColumnType;
use crate::value::{Comparable, ScalarColumn, SqlType, Value};

/// The largest precision [`Decimal`] supports: 28 digits, all of which
/// `rust_decimal` holds exactly (its 96-bit mantissa holds some 29-digit
/// numbers, but not all of them).
pub const MAX_PRECISION: u8 = 28;

/// Plain decimal digits as a database writes them (`-12.50`), parsed
/// without rounding, for drivers that receive decimals as text. Zeros past
/// the 28 fractional digits rust_decimal holds, which a MySQL
/// `DECIMAL(65, 30)` writes, are dropped; any other digit there, or text that
/// is not plain decimal notation, gives `None`.
pub fn parse_digits(text: &str) -> Option<rust_decimal::Decimal> {
    let digits = match text.split_once('.') {
        Some((whole, fraction)) if fraction.len() > usize::from(MAX_PRECISION) => {
            let kept = fraction.trim_end_matches('0');

            if kept.is_empty() {
                whole
            } else {
                &text[..whole.len() + 1 + kept.len()]
            }
        }
        _ => text,
    };

    rust_decimal::Decimal::from_str_exact(digits).ok()
}

/// An exact decimal of at most `P` digits, `S` of them after the point,
/// stored as `NUMERIC(P, S)`.
///
/// As an entity field type it declares the column: `NUMERIC(P, S)` on
/// PostgreSQL, `DECIMAL(P, S)` on MySQL and a scaled `INTEGER` (the value
/// times `10^S`) on SQLite, where `P` is at most 18. Every value is checked
/// in Rust when it is made and when it is decoded, so a value that does not
/// fit fails with a typed [`DecimalError`] before a statement runs. Nothing
/// is rounded.
///
/// Values are kept at scale `S`: `1.5` in a `Decimal<4, 2>` is `1.50`, and
/// equal to a `1.50` read back.
///
/// `P` is between 1 and [`MAX_PRECISION`] and `S` at most `P`; other
/// declarations fail to compile (see [`Supported`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Decimal<const P: u8, const S: u8>(rust_decimal::Decimal)
where
    Digits<P, S>: Supported;

/// A precision and scale, as a type: [`Supported`] says which [`Decimal`]
/// can be declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digits<const P: u8, const S: u8>;

/// The precision `P` and scale `S` of a [`Decimal`] it supports: `P` from 1
/// to [`MAX_PRECISION`] and `S` from 0 to `P`. Implemented only here, for
/// exactly those pairs.
#[diagnostic::on_unimplemented(
    message = "`Decimal` does not support the precision and scale of `{Self}`",
    label = "not a supported `Decimal` declaration",
    note = "`Decimal<P, S>` supports a precision `P` from 1 to 28, the digits rust_decimal holds exactly, and a scale `S` of at most `P`"
)]
pub trait Supported {}

/// A decimal that does not fit the `NUMERIC(P, S)` it was meant for, or text
/// that is not a decimal.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DecimalError {
    /// More digits before the point than `precision - scale`.
    #[error("{value} exceeds NUMERIC({precision},{scale}): more than {} digits before the point", .precision - .scale)]
    OutOfRange {
        /// The value.
        value: rust_decimal::Decimal,
        /// The declared precision.
        precision: u8,
        /// The declared scale.
        scale: u8,
    },
    /// More digits after the point than `scale`, which only rounding could
    /// store.
    #[error(
        "{value} exceeds NUMERIC({precision},{scale}): more than {scale} digits after the point"
    )]
    TooPrecise {
        /// The value.
        value: rust_decimal::Decimal,
        /// The declared precision.
        precision: u8,
        /// The declared scale.
        scale: u8,
    },
    /// Text that is not an exactly representable decimal number.
    #[error("`{0}` is not an exact decimal number")]
    Invalid(String),
}

impl<const P: u8, const S: u8> Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    /// `value` at scale `S`, if it has at most `P - S` digits before the
    /// point and at most `S` significant digits after it.
    pub fn new(value: rust_decimal::Decimal) -> Result<Self, DecimalError> {
        let precision = P;
        let limit = rust_decimal::Decimal::from_i128_with_scale(10_i128.pow(u32::from(P - S)), 0);
        let mut exact = value.normalize();

        if exact.abs().trunc() >= limit {
            return Err(DecimalError::OutOfRange {
                value,
                precision,
                scale: S,
            });
        }

        if exact.scale() > u32::from(S) {
            return Err(DecimalError::TooPrecise {
                value,
                precision,
                scale: S,
            });
        }

        exact.rescale(u32::from(S));

        if exact.is_zero() {
            exact.set_sign_positive(true);
        }

        Ok(Self(exact))
    }

    /// The decimal `scaled / 10^S`, the form SQLite stores.
    pub fn from_scaled(scaled: i64) -> Result<Self, DecimalError> {
        Self::new(rust_decimal::Decimal::from_i128_with_scale(
            i128::from(scaled),
            u32::from(S),
        ))
    }

    /// The value, at scale `S`.
    pub fn get(self) -> rust_decimal::Decimal {
        self.0
    }
}

impl<const P: u8, const S: u8> Deref for Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    type Target = rust_decimal::Decimal;

    fn deref(&self) -> &rust_decimal::Decimal {
        &self.0
    }
}

impl<const P: u8, const S: u8> From<Decimal<P, S>> for rust_decimal::Decimal
where
    Digits<P, S>: Supported,
{
    fn from(value: Decimal<P, S>) -> Self {
        value.0
    }
}

impl<const P: u8, const S: u8> TryFrom<rust_decimal::Decimal> for Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    type Error = DecimalError;

    fn try_from(value: rust_decimal::Decimal) -> Result<Self, DecimalError> {
        Self::new(value)
    }
}

impl<const P: u8, const S: u8> FromStr for Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    type Err = DecimalError;

    /// Parses plain decimal notation (`-12.50`) without rounding.
    fn from_str(text: &str) -> Result<Self, DecimalError> {
        let value = rust_decimal::Decimal::from_str_exact(text)
            .map_err(|_| DecimalError::Invalid(text.to_owned()))?;

        Self::new(value)
    }
}

impl<const P: u8, const S: u8> fmt::Display for Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// A string (`"12.50"`): JSON numbers are floats to most readers.
impl<const P: u8, const S: u8> Serialize for Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    fn serialize<Ser: Serializer>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error> {
        serializer.collect_str(&self.0)
    }
}

/// From a string, checked like [`FromStr`].
impl<'de, const P: u8, const S: u8> Deserialize<'de> for Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Cow::<str>::deserialize(deserializer)?;

        text.parse().map_err(D::Error::custom)
    }
}

/// Compares and orders numerically on every dialect: as `numeric` or
/// `DECIMAL`, and on SQLite as integers scaled by the same `10^S`.
impl<const P: u8, const S: u8> Comparable for Decimal<P, S> where Digits<P, S>: Supported {}

/// Binds [`Value::Decimal`] at scale `S`. Decodes a [`Value::Decimal`], or a
/// [`Value::I64`] as SQLite's scaled integer (`value * 10^S`); either must
/// fit `NUMERIC(P, S)`.
impl<const P: u8, const S: u8> ScalarColumn for Decimal<P, S>
where
    Digits<P, S>: Supported,
{
    type Base = Self;
    const SQL_TYPE: SqlType = SqlType::Decimal;
    const COLUMN_TYPE: ColumnType = ColumnType::Decimal {
        precision: P,
        scale: S,
    };

    fn to_value(&self) -> Value {
        Value::Decimal(self.0)
    }

    fn from_value(v: Value) -> Result<Self, DecodeError> {
        let decoded = match v {
            Value::Decimal(value) => Self::new(value),
            Value::I64(scaled) => Self::from_scaled(scaled),
            other => return Err(DecodeError::type_mismatch(SqlType::Decimal, &other)),
        };

        decoded.map_err(|e| DecodeError::new(e.to_string()))
    }
}

#[cfg(test)]
mod tests;
