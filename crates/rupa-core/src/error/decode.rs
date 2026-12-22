//! [`DecodeError`]: why a value could not be decoded into a field's type.

use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;

use super::Shared;
use crate::binary::BytesTooLong;
use crate::custom::{CustomType, UnknownBit, UnknownLabel};
#[cfg(feature = "decimal")]
use crate::decimal::DecimalError;
use crate::value::{SqlType, Value};
use crate::varchar::TooLong;

/// A value could not be decoded into the requested Rust type.
///
/// [`reason`](Self::reason) says why; where a parser or a bounded type
/// refused the value, [`source`](StdError::source) is that type's own error.
/// `Clone` but not `PartialEq`, as the reason can carry a parser's error:
/// match on the reason instead.
#[derive(Debug, Clone)]
pub struct DecodeError {
    column: Option<&'static str>,
    reason: DecodeReason,
}

/// Why a value could not be decoded, as [`DecodeError::reason`] returns it.
///
/// A variant that holds an error has it as its
/// [`source`](StdError::source): the error itself, not the [`Shared`] that
/// keeps the reason `Clone`.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum DecodeReason {
    /// The value is of another SQL type than the field reads.
    #[error("expected {expected:?}, got {found:?}")]
    Mismatch {
        /// The type the field reads.
        expected: SqlType,
        /// The value's type.
        found: SqlType,
    },
    /// `NULL` for a field that is not optional.
    #[error("expected {expected:?}, got NULL")]
    Null {
        /// The type the field reads.
        expected: SqlType,
    },
    /// Text longer than its [`VarChar`](crate::varchar::VarChar) allows.
    #[error("{0}")]
    TextTooLong(#[source] TooLong),
    /// Bytes longer than their [`VarBinary`](crate::binary::VarBinary)
    /// allows.
    #[error("{0}")]
    BytesTooLong(#[source] BytesTooLong),
    /// Bytes of another length than an `[u8; N]` field holds.
    #[error("expected exactly {expected} bytes, got {len}")]
    BytesLength {
        /// The field's length, `N`.
        expected: usize,
        /// The number of bytes.
        len: usize,
    },
    /// A decimal that does not fit its
    /// [`Decimal<P, S>`](crate::decimal::Decimal): too many digits before
    /// or after the point.
    #[cfg(feature = "decimal")]
    #[error("{0}")]
    Decimal(#[source] DecimalError),
    /// A label the field's [`EnumValue`](crate::custom::EnumValue) does not
    /// have.
    #[error("{0}")]
    UnknownLabel(#[source] UnknownLabel),
    /// A bit of a set that the field's enum has no variant for.
    #[error("{0}")]
    UnknownBit(#[source] UnknownBit),
    /// A value of a composite type with fewer fields than the Rust type
    /// decodes.
    #[error(
        "a value of the composite type {} has fewer fields than its type",
        .ty.composite_name().quoted()
    )]
    MissingField {
        /// The composite type; [`CustomType::composite_name`] names it. A
        /// reference, so every error that can carry this one stays small.
        ty: &'static CustomType,
    },
    /// An element of an array is `NULL`, and the field's elements are not
    /// `Option`s: the field is a `Vec<T>`, not a `Vec<Option<T>>`.
    #[error("element {index} of the array is NULL; read it into a `Vec<Option<T>>`")]
    NullElement {
        /// The element's position, counted from 0.
        index: usize,
    },
    /// A JSON document that does not deserialize into the field's type.
    #[error("{0}")]
    Json(#[source] Shared<serde_json::Error>),
    /// A [`ScalarColumn`](crate::value::ScalarColumn) implementation refused
    /// the value with its own error ([`DecodeError::other`]).
    #[error("{0}")]
    Other(#[source] Shared<dyn StdError + Send + Sync>),
    /// A [`ScalarColumn`](crate::value::ScalarColumn) implementation refused
    /// the value with a message ([`DecodeError::new`]).
    #[error("{0}")]
    Message(Cow<'static, str>),
}

impl DecodeError {
    /// An error with `message` and no column yet, for a refusal no error
    /// type describes. Prefer [`other`](Self::other) when one does.
    pub fn new(message: impl Into<Cow<'static, str>>) -> Self {
        Self::from(DecodeReason::Message(message.into()))
    }

    /// The value was refused with `source`, which
    /// [`source`](StdError::source) returns.
    pub fn other(source: impl StdError + Send + Sync + 'static) -> Self {
        Self::from(DecodeReason::Other(Shared::erase(source)))
    }

    /// `got` is not a value of the `expected` type. Only `got`'s type is
    /// kept, never the value itself.
    pub fn type_mismatch(expected: SqlType, got: &Value) -> Self {
        let reason = match got {
            Value::Null(_) => DecodeReason::Null { expected },
            other => DecodeReason::Mismatch {
                expected,
                found: other.sql_type(),
            },
        };

        Self::from(reason)
    }

    /// Attributes the error to `column`, unless it already names one.
    pub fn in_column(mut self, column: &'static str) -> Self {
        self.column.get_or_insert(column);
        self
    }

    /// The column being decoded, when known.
    pub fn column(&self) -> Option<&'static str> {
        self.column
    }

    /// Why the value was refused.
    pub fn reason(&self) -> &DecodeReason {
        &self.reason
    }

    /// Why the value was refused, by value.
    pub fn into_reason(self) -> DecodeReason {
        self.reason
    }
}

impl From<DecodeReason> for DecodeError {
    fn from(reason: DecodeReason) -> Self {
        Self {
            column: None,
            reason,
        }
    }
}

impl From<TooLong> for DecodeError {
    fn from(error: TooLong) -> Self {
        Self::from(DecodeReason::TextTooLong(error))
    }
}

impl From<BytesTooLong> for DecodeError {
    fn from(error: BytesTooLong) -> Self {
        Self::from(DecodeReason::BytesTooLong(error))
    }
}

impl From<UnknownBit> for DecodeError {
    fn from(error: UnknownBit) -> Self {
        Self::from(DecodeReason::UnknownBit(error))
    }
}

impl From<UnknownLabel> for DecodeError {
    fn from(error: UnknownLabel) -> Self {
        Self::from(DecodeReason::UnknownLabel(error))
    }
}

#[cfg(feature = "decimal")]
impl From<DecimalError> for DecodeError {
    fn from(error: DecimalError) -> Self {
        Self::from(DecodeReason::Decimal(error))
    }
}

impl From<serde_json::Error> for DecodeError {
    fn from(error: serde_json::Error) -> Self {
        Self::from(DecodeReason::Json(Shared::new(error)))
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(column) = self.column {
            write!(f, "column `{column}`: ")?;
        }

        fmt::Display::fmt(&self.reason, f)
    }
}

/// The reason's source: the refusing type's own error, where there is one.
impl StdError for DecodeError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.reason.source()
    }
}

#[cfg(test)]
mod tests;
