//! [`ValueRef`]: a value bound to a statement for one call, borrowed from
//! the caller where it can be.

use bytes::Bytes;

use super::{SqlType, Value};
use crate::custom::EnumLabel;

/// A value bound to a parameter slot for one call: text, bytes and JSON
/// borrowed from the caller, plain scalars by value, anything else as a
/// [`Value`] (borrowed, or made for the call).
///
/// A prepared statement binds these without copying them into a [`Value`]
/// first. Drivers bind every variant; the ones they don't handle directly
/// they bind through [`as_value`](Self::as_value).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ValueRef<'a> {
    /// `NULL`, of the given type.
    Null(SqlType),
    /// A boolean.
    Bool(bool),
    /// A 16-bit integer.
    I16(i16),
    /// A 32-bit integer.
    I32(i32),
    /// A 64-bit integer.
    I64(i64),
    /// A 32-bit float.
    F32(f32),
    /// A 64-bit float.
    F64(f64),
    /// Borrowed text.
    Text(&'a str),
    /// Borrowed bytes.
    Bytes(&'a [u8]),
    /// A borrowed JSON document.
    Json(&'a serde_json::Value),
    /// A label of an enum column, which borrows its text from the type.
    Enum(EnumLabel),
    /// Any value, borrowed.
    Value(&'a Value),
    /// Any value, made for this call (a UUID or a timestamp, say).
    Owned(Value),
}

impl ValueRef<'_> {
    /// The value's SQL type.
    pub fn sql_type(&self) -> SqlType {
        match self {
            ValueRef::Null(ty) => *ty,
            ValueRef::Bool(_) => SqlType::Bool,
            ValueRef::I16(_) => SqlType::I16,
            ValueRef::I32(_) => SqlType::I32,
            ValueRef::I64(_) => SqlType::I64,
            ValueRef::F32(_) => SqlType::F32,
            ValueRef::F64(_) => SqlType::F64,
            ValueRef::Text(_) => SqlType::Text,
            ValueRef::Bytes(_) => SqlType::Bytes,
            ValueRef::Json(_) => SqlType::Json,
            ValueRef::Enum(label) => SqlType::Custom(label.ty()),
            ValueRef::Value(value) => value.sql_type(),
            ValueRef::Owned(value) => value.sql_type(),
        }
    }

    /// The same value, borrowed from this one: no copy, whatever it holds.
    pub fn reborrow(&self) -> ValueRef<'_> {
        match self {
            ValueRef::Null(ty) => ValueRef::Null(*ty),
            ValueRef::Bool(b) => ValueRef::Bool(*b),
            ValueRef::I16(n) => ValueRef::I16(*n),
            ValueRef::I32(n) => ValueRef::I32(*n),
            ValueRef::I64(n) => ValueRef::I64(*n),
            ValueRef::F32(n) => ValueRef::F32(*n),
            ValueRef::F64(n) => ValueRef::F64(*n),
            ValueRef::Text(s) => ValueRef::Text(s),
            ValueRef::Bytes(b) => ValueRef::Bytes(b),
            ValueRef::Json(j) => ValueRef::Json(j),
            ValueRef::Enum(label) => ValueRef::Enum(*label),
            ValueRef::Value(value) => ValueRef::Value(value),
            ValueRef::Owned(value) => ValueRef::Value(value),
        }
    }

    /// The value as an owned [`Value`], copying what is borrowed.
    pub fn to_value(&self) -> Value {
        match self {
            ValueRef::Null(ty) => Value::Null(*ty),
            ValueRef::Bool(b) => Value::Bool(*b),
            ValueRef::I16(n) => Value::I16(*n),
            ValueRef::I32(n) => Value::I32(*n),
            ValueRef::I64(n) => Value::I64(*n),
            ValueRef::F32(n) => Value::F32(*n),
            ValueRef::F64(n) => Value::F64(*n),
            ValueRef::Text(s) => Value::Text((*s).to_owned()),
            ValueRef::Bytes(b) => Value::Bytes(Bytes::copy_from_slice(b)),
            ValueRef::Json(j) => Value::Json((*j).clone()),
            ValueRef::Enum(label) => Value::Enum(*label),
            ValueRef::Value(value) => (*value).clone(),
            ValueRef::Owned(value) => value.clone(),
        }
    }

    /// The value as an owned [`Value`]: one made for the call is moved, a
    /// borrowed one copied.
    pub fn into_value(self) -> Value {
        match self {
            ValueRef::Owned(value) => value,
            other => other.to_value(),
        }
    }

    /// The [`Value`] this holds, if it holds one: what a driver binds for
    /// the variants it has no direct binding of.
    pub fn as_value(&self) -> Option<&Value> {
        match self {
            ValueRef::Value(value) => Some(value),
            ValueRef::Owned(value) => Some(value),
            _ => None,
        }
    }

    /// Whether this is `NULL`.
    pub fn is_null(&self) -> bool {
        match self {
            ValueRef::Null(_) => true,
            ValueRef::Value(value) => value.is_null(),
            ValueRef::Owned(value) => value.is_null(),
            _ => false,
        }
    }
}

impl Value {
    /// The value borrowed as a [`ValueRef`].
    pub fn as_value_ref(&self) -> ValueRef<'_> {
        match self {
            Value::Null(ty) => ValueRef::Null(*ty),
            Value::Bool(b) => ValueRef::Bool(*b),
            Value::I16(n) => ValueRef::I16(*n),
            Value::I32(n) => ValueRef::I32(*n),
            Value::I64(n) => ValueRef::I64(*n),
            Value::F32(n) => ValueRef::F32(*n),
            Value::F64(n) => ValueRef::F64(*n),
            Value::Text(s) => ValueRef::Text(s),
            Value::Bytes(b) => ValueRef::Bytes(b),
            Value::Json(j) => ValueRef::Json(j),
            Value::Enum(label) => ValueRef::Enum(*label),
            #[allow(unreachable_patterns)]
            other => ValueRef::Value(other),
        }
    }
}

impl From<Value> for ValueRef<'_> {
    fn from(value: Value) -> Self {
        ValueRef::Owned(value)
    }
}
