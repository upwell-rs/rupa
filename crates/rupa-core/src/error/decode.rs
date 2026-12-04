//! [`DecodeError`]: why a value could not be decoded into a field's type.

use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use crate::binary::BytesTooLong;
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
/// [`source`](StdError::source), the error itself rather than the `Arc`
/// that keeps the reason `Clone`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum DecodeReason {
    /// The value is of another SQL type than the field reads.
    Mismatch {
        /// The type the field reads.
        expected: SqlType,
        /// The value's type.
        found: SqlType,
    },
    /// `NULL` for a field that is not optional.
    Null {
        /// The type the field reads.
        expected: SqlType,
    },
    /// Text longer than its [`VarChar`](crate::varchar::VarChar) allows.
    TextTooLong(TooLong),
    /// Bytes longer than their [`VarBinary`](crate::binary::VarBinary)
    /// allows.
    BytesTooLong(BytesTooLong),
    /// Bytes of another length than an `[u8; N]` field holds.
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
    Decimal(DecimalError),
    /// A JSON document that does not deserialize into the field's type.
    Json(Arc<serde_json::Error>),
    /// A [`ScalarColumn`](crate::value::ScalarColumn) implementation refused
    /// the value with its own error ([`DecodeError::other`]).
    Other(Arc<dyn StdError + Send + Sync>),
    /// A [`ScalarColumn`](crate::value::ScalarColumn) implementation refused
    /// the value with a message ([`DecodeError::new`]).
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
        Self::from(DecodeReason::Other(Arc::new(source)))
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

#[cfg(feature = "decimal")]
impl From<DecimalError> for DecodeError {
    fn from(error: DecimalError) -> Self {
        Self::from(DecodeReason::Decimal(error))
    }
}

impl From<serde_json::Error> for DecodeError {
    fn from(error: serde_json::Error) -> Self {
        Self::from(DecodeReason::Json(Arc::new(error)))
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

impl fmt::Display for DecodeReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeReason::Mismatch { expected, found } => {
                write!(f, "expected {expected:?}, got {found:?}")
            }
            DecodeReason::Null { expected } => write!(f, "expected {expected:?}, got NULL"),
            DecodeReason::TextTooLong(error) => fmt::Display::fmt(error, f),
            DecodeReason::BytesTooLong(error) => fmt::Display::fmt(error, f),
            DecodeReason::BytesLength { expected, len } => {
                write!(f, "expected exactly {expected} bytes, got {len}")
            }
            #[cfg(feature = "decimal")]
            DecodeReason::Decimal(error) => fmt::Display::fmt(error, f),
            DecodeReason::Json(error) => fmt::Display::fmt(error, f),
            DecodeReason::Other(error) => fmt::Display::fmt(error, f),
            DecodeReason::Message(message) => f.write_str(message),
        }
    }
}

/// The error the reason holds, unwrapped from its `Arc`.
impl StdError for DecodeReason {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            DecodeReason::TextTooLong(error) => Some(error),
            DecodeReason::BytesTooLong(error) => Some(error),
            #[cfg(feature = "decimal")]
            DecodeReason::Decimal(error) => Some(error),
            DecodeReason::Json(error) => Some(&**error),
            DecodeReason::Other(error) => Some(&**error),
            DecodeReason::Mismatch { .. }
            | DecodeReason::Null { .. }
            | DecodeReason::BytesLength { .. }
            | DecodeReason::Message(_) => None,
        }
    }
}

#[cfg(test)]
mod tests;
