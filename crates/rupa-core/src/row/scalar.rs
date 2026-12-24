//! A row of one scalar decodes as that scalar: what a single projected
//! expression ([`SelectBuilder::column`](crate::builder::SelectBuilder::column),
//! [`count`](crate::builder::SelectBuilder::count)) yields.
//!
//! Every non-nullable built-in scalar but `bool` and bytes is a [`FromRow`],
//! and so is an enum that derives `EnumValue`:
//! `bool` already shapes `exists()` and write results, and `Option<T>` an
//! optional row, so neither can be a row type too.

use crate::entity::FromRow;
use crate::error::ResultError;
use crate::row::Row;
use crate::value::ScalarColumn;
use crate::varchar::VarChar;

/// Decodes column 0 of `row` as `T`: the row of a scalar type of one's own,
/// such as an enum `#[derive(EnumValue)]` makes. Not public API.
#[doc(hidden)]
pub fn first<T: ScalarColumn>(row: &dyn Row) -> Result<T, ResultError> {
    Ok(T::from_value(row.get(0, T::SQL_TYPE)?)?)
}

macro_rules! scalar_row {
    ($($(#[$m:meta])* $t:ty),* $(,)?) => {$(
        $(#[$m])*
        impl FromRow for $t {
            fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
                first(row)
            }
        }
    )*};
}

scalar_row! {
    i16,
    i32,
    i64,
    f32,
    f64,
    String,
    #[cfg(feature = "uuid")] uuid::Uuid,
    #[cfg(feature = "chrono")] chrono::NaiveDate,
    #[cfg(feature = "chrono")] chrono::NaiveTime,
    #[cfg(feature = "chrono")] chrono::NaiveDateTime,
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::Utc>,
}

impl<const N: usize> FromRow for VarChar<N> {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        first(row)
    }
}

#[cfg(feature = "decimal")]
impl<const P: u8, const S: u8> FromRow for crate::decimal::Decimal<P, S>
where
    crate::decimal::Digits<P, S>: crate::decimal::Supported,
{
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        first(row)
    }
}
