//! Composite values in PostgreSQL's binary record format: the number of
//! fields, then each field's type and length-prefixed value, `-1` for a
//! `NULL`. The server describes a composite type with its fields' names and
//! types, so both directions check the fields against the Rust type's before
//! a value moves: a type with a field more, one fewer or two swapped is a
//! [`FieldMismatch`], never a value in the wrong field.

use std::error::Error as StdError;
use std::fmt;

use bytes::{BufMut, BytesMut};
use postgres_types::{Field, FromSql, IsNull, Kind, ToSql, Type};
use rupa_core::Value;
use rupa_core::custom::{CompositeValue, CustomType, FieldMismatch};

use crate::decode::{BoxError, ReadError, decode};
use crate::shared::Param;

/// The fields of `ty`, a composite type, checked against those `custom`
/// declares.
fn fields<'t>(custom: &'static CustomType, ty: &'t Type) -> Result<&'t [Field], FieldMismatch> {
    let fields = match ty.kind() {
        Kind::Composite(fields) => fields.as_slice(),
        _ => &[],
    };

    FieldMismatch::check(custom, fields.iter().map(Field::name))?;

    Ok(fields)
}

/// Writes `value` as a value of `ty`, a composite type with the same fields.
pub(crate) fn write(
    value: &CompositeValue,
    ty: &Type,
    out: &mut BytesMut,
) -> Result<IsNull, BoxError> {
    if !matches!(ty.kind(), Kind::Composite(_)) {
        return Err(Box::new(WriteError::NotComposite(ty.clone())));
    }

    let fields = fields(value.ty(), ty)?;

    out.put_i32(i32::try_from(fields.len())?);

    for (field, value) in fields.iter().zip(value.fields()) {
        let at = out.len();

        out.put_u32(field.type_().oid());
        out.put_i32(0);

        let len = match Param(value).to_sql(field.type_(), out)? {
            IsNull::Yes => -1,
            IsNull::No => i32::try_from(out.len() - at - 8)?,
        };

        out[at + 4..at + 8].copy_from_slice(&len.to_be_bytes());
    }

    Ok(IsNull::No)
}

/// A composite value read from the wire, borrowed from the row.
pub(crate) struct Record<'a>(&'a [u8]);

impl<'a> FromSql<'a> for Record<'a> {
    fn from_sql(_: &Type, raw: &'a [u8]) -> Result<Self, BoxError> {
        Ok(Self(raw))
    }

    fn accepts(ty: &Type) -> bool {
        matches!(ty.kind(), Kind::Composite(_))
    }
}

/// Reads `record`, a value of `ty`, as one of `custom`, whose fields are
/// read as the types `custom` declares.
pub(crate) fn read(
    custom: &'static CustomType,
    ty: &Type,
    Record(mut raw): Record<'_>,
) -> Result<Value, ReadError> {
    let fields = fields(custom, ty).map_err(ReadError::Fields)?;
    let count = take_i32(&mut raw)?;
    let mut values = Vec::with_capacity(fields.len());

    if usize::try_from(count).ok() != Some(fields.len()) {
        return Err(Malformed::Count(count).into());
    }

    for (field, declared) in fields.iter().zip(custom.fields()) {
        let _oid = take(&mut raw, 4)?;
        let len = take_i32(&mut raw)?;
        let bytes = match usize::try_from(len) {
            Ok(len) => Some(take(&mut raw, len)?),
            Err(_) => None,
        };
        let value =
            decode(field.type_(), bytes, declared.sql_type).map_err(|e| ReadError::Field {
                name: declared.name,
                source: Box::new(e),
            })?;

        values.push(value);
    }

    if !raw.is_empty() {
        return Err(Malformed::Trailing.into());
    }

    Ok(Value::Composite(CompositeValue::new(custom, values)))
}

/// The next `len` bytes of `raw`.
fn take<'a>(raw: &mut &'a [u8], len: usize) -> Result<&'a [u8], Malformed> {
    let Some((head, rest)) = raw.split_at_checked(len) else {
        return Err(Malformed::Short);
    };

    *raw = rest;

    Ok(head)
}

/// The next four bytes of `raw`, as a big-endian `i32`.
fn take_i32(raw: &mut &[u8]) -> Result<i32, Malformed> {
    let bytes = take(raw, 4)?;

    Ok(i32::from_be_bytes(bytes.try_into().expect("four bytes")))
}

/// A composite value that cannot be bound as the type the server asks for.
/// It reaches a caller as the source of the [`tokio_postgres::Error`] in a
/// `PgError::Db`.
#[must_use]
#[non_exhaustive]
#[derive(Debug)]
pub enum WriteError {
    /// The parameter is of this type, which is no composite.
    NotComposite(Type),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::NotComposite(ty) => write!(f, "cannot bind a composite as {ty}"),
        }
    }
}

impl StdError for WriteError {}

/// A record the server sent that is not one of its type's, as
/// [`ReadError::Malformed`] carries it.
#[must_use]
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Malformed {
    /// It has another number of fields than its type.
    Count(i32),
    /// It ends inside a field.
    Short,
    /// Bytes follow its last field.
    Trailing,
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Malformed::Count(count) => {
                write!(f, "a composite value has {count} fields, not its type's")
            }
            Malformed::Short => f.write_str("a composite value ends inside a field"),
            Malformed::Trailing => f.write_str("bytes follow a composite value's last field"),
        }
    }
}

impl StdError for Malformed {}

impl From<Malformed> for ReadError {
    fn from(malformed: Malformed) -> Self {
        ReadError::Malformed(malformed)
    }
}

#[cfg(test)]
mod tests;
