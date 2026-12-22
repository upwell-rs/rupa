//! [`RowError`]: why a driver could not read a column of a result row.

use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;

use super::Shared;
use crate::custom::FieldMismatch;
use crate::value::SqlType;

/// The error a driver's library read a column with, shared so that
/// [`RowError`] stays `Clone`; [`source`](StdError::source) returns that
/// error itself.
pub type RowSource = Shared<dyn StdError + Send + Sync>;

/// A driver could not produce a value from a row.
///
/// Each variant names the column by position (`index`) and, past
/// [`IndexOutOfRange`](Self::IndexOutOfRange), the type it was read as
/// (`want`). `found` is what the column held: the database's name for the
/// column's type (`int4`, `DOUBLE`) where the driver knows it, else the
/// kind of value it read (SQLite's storage class, a MySQL protocol value).
/// The value itself is never copied into the error.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum RowError {
    /// The row has fewer columns than the query projected.
    #[error("column index {index} out of range (row has {len} columns)")]
    IndexOutOfRange {
        /// The requested column.
        index: usize,
        /// The row's width.
        len: usize,
    },
    /// The column holds a type that is never read as `want`.
    #[error("column {index}: cannot read {found} as {want:?}")]
    Mismatch {
        /// The column.
        index: usize,
        /// The type it was read as.
        want: SqlType,
        /// What it holds.
        found: Cow<'static, str>,
    },
    /// An integer does not fit the integer type `want`.
    #[error("column {index}: value {value} does not fit {want:?}")]
    OutOfRange {
        /// The column.
        index: usize,
        /// The type it was read as.
        want: SqlType,
        /// The integer read; `i128` holds every signed and unsigned one.
        value: i128,
    },
    /// The column holds a type that `want` is read from, but this value is
    /// not a `want`: text that is not UTF-8, a UUID, a date or JSON, or
    /// decimal digits that do not fit.
    #[error("column {index}: {found} value is not a valid {want:?}{}", Reason(source.as_ref()))]
    Invalid {
        /// The column.
        index: usize,
        /// The type it was read as.
        want: SqlType,
        /// What it holds.
        found: Cow<'static, str>,
        /// Why the value was refused, when the parser said.
        #[source]
        source: Option<RowSource>,
    },
    /// The driver's database library could not read the column as `want`.
    #[error("column {index}: cannot read as {want:?}: {source}")]
    Read {
        /// The column.
        index: usize,
        /// The type it was read as.
        want: SqlType,
        /// The library's error.
        #[source]
        source: RowSource,
    },
    /// Values of `ty` need a cargo feature (`chrono`, `uuid`, `decimal`) the
    /// driver was built without; [`SqlType::feature`] names it.
    #[error("{ty:?} values need the `{}` feature", ty.feature().unwrap_or("?"))]
    NotEnabled {
        /// The type read or bound.
        ty: SqlType,
    },
    /// The column is of a composite type whose fields in the database are
    /// not those its Rust type declares, in number or in order.
    #[error("column {index}: {source}")]
    Fields {
        /// The column.
        index: usize,
        /// The fields that differ.
        #[source]
        source: Box<FieldMismatch>,
    },
    /// The column is an array of more than one dimension, which no `Vec`
    /// holds: an array column is a `Vec` of its elements.
    #[error("column {index}: an array of {dimensions} dimensions is read only with one")]
    Dimensions {
        /// The column.
        index: usize,
        /// The array's dimensions.
        dimensions: u32,
    },
}

impl RowError {
    /// Column `index` holds an array of `dimensions` dimensions, more than
    /// one.
    pub fn dimensions(index: usize, dimensions: u32) -> Self {
        RowError::Dimensions { index, dimensions }
    }

    /// Column `index` holds `found`, which is never read as `want`.
    pub fn mismatch(index: usize, want: SqlType, found: impl Into<Cow<'static, str>>) -> Self {
        RowError::Mismatch {
            index,
            want,
            found: found.into(),
        }
    }

    /// The integer `value` in column `index` does not fit `want`.
    pub fn out_of_range(index: usize, want: SqlType, value: impl Into<i128>) -> Self {
        RowError::OutOfRange {
            index,
            want,
            value: value.into(),
        }
    }

    /// The `found` value in column `index` is not a valid `want`, for no
    /// reason the parser gave.
    pub fn invalid(index: usize, want: SqlType, found: impl Into<Cow<'static, str>>) -> Self {
        RowError::Invalid {
            index,
            want,
            found: found.into(),
            source: None,
        }
    }

    /// The `found` value in column `index` is not a valid `want`, as
    /// `source` says.
    pub fn invalid_because(
        index: usize,
        want: SqlType,
        found: impl Into<Cow<'static, str>>,
        source: impl StdError + Send + Sync + 'static,
    ) -> Self {
        RowError::Invalid {
            index,
            want,
            found: found.into(),
            source: Some(RowSource::erase(source)),
        }
    }

    /// The driver's library failed with `source` reading column `index` as
    /// `want`.
    pub fn read(
        index: usize,
        want: SqlType,
        source: impl StdError + Send + Sync + 'static,
    ) -> Self {
        RowError::Read {
            index,
            want,
            source: RowSource::erase(source),
        }
    }

    /// Column `index` is of a composite type whose fields differ from what
    /// its Rust type declares, as `source` says.
    pub fn fields(index: usize, source: FieldMismatch) -> Self {
        RowError::Fields {
            index,
            source: Box::new(source),
        }
    }

    /// Values of `ty` need a cargo feature (`chrono`, `uuid`, `decimal`)
    /// that is not enabled.
    pub fn not_enabled(ty: SqlType) -> Self {
        RowError::NotEnabled { ty }
    }
}

/// `": {source}"`, or nothing.
struct Reason<'a>(Option<&'a RowSource>);

impl fmt::Display for Reason<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(source) => write!(f, ": {source}"),
            None => Ok(()),
        }
    }
}
