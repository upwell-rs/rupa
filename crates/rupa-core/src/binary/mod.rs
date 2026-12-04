//! Bytes that keep their length in their type: bounded [`VarBinary<N>`] and
//! fixed-length `[u8; N]`.

use std::borrow::Borrow;
use std::ops::Deref;

use serde::de::{Deserialize, Deserializer, Error as _};
use serde::{Serialize, Serializer};

use crate::error::{DecodeError, DecodeReason};
use crate::expr::IntoOperand;
use crate::ir::ExprNode;
use crate::schema::ColumnType;
use crate::scope::Free;
use crate::value::{Comparable, ScalarColumn, SqlType, Value, ValueRef};

/// At most `N` bytes, stored as `VARBINARY(N)` on MySQL and as `BYTEA` with a
/// length check on PostgreSQL.
///
/// As an entity field type it gives the column a length, so MySQL can key
/// and index it where unbounded `Vec<u8>` columns are refused. Construction
/// checks the length; a stored value longer than `N` fails to decode.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VarBinary<const N: usize>(Vec<u8>);

/// Bytes longer than the [`VarBinary`] they were meant for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{len} bytes exceed the limit of {max}")]
pub struct BytesTooLong {
    /// The limit.
    pub max: usize,
    /// The number of bytes.
    pub len: usize,
}

/// The checked column length of a binary type of `N` bytes.
struct Length<const N: usize>;

impl<const N: usize> Length<N> {
    const BYTES: u32 = {
        assert!(
            N > 0 && N <= u32::MAX as usize,
            "a binary length must be between 1 and u32::MAX"
        );

        N as u32
    };
}

impl<const N: usize> VarBinary<N> {
    /// `bytes`, if there are at most `N` of them. Owned bytes are kept
    /// without a copy; borrowed bytes are checked before they are copied, so
    /// refused bytes are never copied. The check reads `bytes.as_ref()`, which
    /// must be the bytes `bytes.into()` yields, as it is for every standard
    /// byte and string type.
    pub fn new<B: AsRef<[u8]> + Into<Vec<u8>>>(bytes: B) -> Result<Self, BytesTooLong> {
        Self::check(bytes.as_ref())?;

        Ok(Self(bytes.into()))
    }

    /// Whether `bytes` fit, without copying them.
    pub fn check(bytes: &[u8]) -> Result<(), BytesTooLong> {
        if bytes.len() > N {
            return Err(BytesTooLong {
                max: N,
                len: bytes.len(),
            });
        }

        Ok(())
    }

    /// The bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The bytes, without the length bound.
    pub fn into_vec(self) -> Vec<u8> {
        self.0
    }
}

impl<const N: usize> Deref for VarBinary<N> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl<const N: usize> AsRef<[u8]> for VarBinary<N> {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl<const N: usize> Borrow<[u8]> for VarBinary<N> {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}

impl<const N: usize> PartialEq<[u8]> for VarBinary<N> {
    fn eq(&self, other: &[u8]) -> bool {
        self.0 == other
    }
}

impl<const N: usize> PartialEq<&[u8]> for VarBinary<N> {
    fn eq(&self, other: &&[u8]) -> bool {
        self.0 == *other
    }
}

impl<const N: usize> TryFrom<Vec<u8>> for VarBinary<N> {
    type Error = BytesTooLong;

    fn try_from(bytes: Vec<u8>) -> Result<Self, BytesTooLong> {
        Self::new(bytes)
    }
}

impl<const N: usize> TryFrom<&[u8]> for VarBinary<N> {
    type Error = BytesTooLong;

    fn try_from(bytes: &[u8]) -> Result<Self, BytesTooLong> {
        Self::check(bytes)?;

        Ok(Self(bytes.to_vec()))
    }
}

/// Written like `Vec<u8>`.
impl<const N: usize> Serialize for VarBinary<N> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

/// Read like `Vec<u8>`, then checked against `N`.
impl<'de, const N: usize> Deserialize<'de> for VarBinary<N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bytes = Vec::<u8>::deserialize(deserializer)?;

        Self::new(bytes).map_err(D::Error::custom)
    }
}

/// Compares a `VarBinary<N>` column with a byte slice, which needs no length
/// check because it is never stored.
impl<const N: usize> IntoOperand<VarBinary<N>> for &[u8] {
    type Scope = Free;

    fn into_operand(self) -> ExprNode {
        ExprNode::Value(Value::Bytes(self.to_vec()))
    }
}

/// Compares a `VarBinary<N>` column with owned bytes.
impl<const N: usize> IntoOperand<VarBinary<N>> for Vec<u8> {
    type Scope = Free;

    fn into_operand(self) -> ExprNode {
        ExprNode::Value(Value::Bytes(self))
    }
}

/// Compares a `[u8; N]` column with a byte slice of any length; one of
/// another length matches nothing.
impl<const N: usize> IntoOperand<[u8; N]> for &[u8] {
    type Scope = Free;

    fn into_operand(self) -> ExprNode {
        ExprNode::Value(Value::Bytes(self.to_vec()))
    }
}

/// Compares a `[u8; N]` column with owned bytes.
impl<const N: usize> IntoOperand<[u8; N]> for Vec<u8> {
    type Scope = Free;

    fn into_operand(self) -> ExprNode {
        ExprNode::Value(Value::Bytes(self))
    }
}

impl<const N: usize> Comparable for VarBinary<N> {}

impl<const N: usize> ScalarColumn for VarBinary<N> {
    type Base = Self;
    const SQL_TYPE: SqlType = SqlType::Bytes;
    const COLUMN_TYPE: ColumnType = ColumnType::VarBinary(Length::<N>::BYTES);

    fn to_value(&self) -> Value {
        Value::Bytes(self.0.clone())
    }

    fn to_value_ref(&self) -> ValueRef<'_> {
        ValueRef::Bytes(&self.0)
    }

    fn from_value(v: Value) -> Result<Self, DecodeError> {
        match v {
            Value::Bytes(bytes) => Self::new(bytes).map_err(DecodeError::from),
            other => Err(DecodeError::type_mismatch(SqlType::Bytes, &other)),
        }
    }
}

impl<const N: usize> Comparable for [u8; N] {}

/// Exactly `N` bytes (hashes, tokens, keys), stored with an exact length check
/// as `VARBINARY(N)` on MySQL and `BYTEA` on PostgreSQL. A stored value of any
/// other length fails to decode.
impl<const N: usize> ScalarColumn for [u8; N] {
    type Base = Self;
    const SQL_TYPE: SqlType = SqlType::Bytes;
    const COLUMN_TYPE: ColumnType = ColumnType::Binary(Length::<N>::BYTES);

    fn to_value(&self) -> Value {
        Value::Bytes(self.to_vec())
    }

    fn to_value_ref(&self) -> ValueRef<'_> {
        ValueRef::Bytes(self)
    }

    fn from_value(v: Value) -> Result<Self, DecodeError> {
        match v {
            Value::Bytes(bytes) => <[u8; N]>::try_from(bytes).map_err(|bytes| {
                DecodeError::from(DecodeReason::BytesLength {
                    expected: N,
                    len: bytes.len(),
                })
            }),
            other => Err(DecodeError::type_mismatch(SqlType::Bytes, &other)),
        }
    }
}

#[cfg(test)]
mod tests;
