//! Arrays in PostgreSQL's binary format: the number of dimensions, whether
//! an element is `NULL`, the element type, each dimension's length and
//! lower bound, then each element length-prefixed, `-1` for a `NULL`. Each
//! element is written and read as a value of its own, so arrays of enums
//! and composites take the same paths as their columns.

use std::error::Error as StdError;
use std::fmt;

use bytes::{BufMut, BytesMut};
use postgres_types::{FromSql, IsNull, Kind, ToSql, Type};
use rupa_core::Value;
use rupa_core::custom::{ArrayValue, CustomType};

use crate::decode::{BoxError, ReadError, decode};
use crate::shared::Param;

/// Writes `value` as a value of `ty`, an array type, in one dimension.
pub(crate) fn write(value: &ArrayValue, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxError> {
    let Kind::Array(member) = ty.kind() else {
        return Err(Box::new(ArrayWriteError::NotArray(ty.clone())));
    };
    let elements = value.elements();

    out.put_i32(i32::from(!elements.is_empty()));
    out.put_i32(i32::from(elements.iter().any(Value::is_null)));
    out.put_u32(member.oid());

    if !elements.is_empty() {
        out.put_i32(i32::try_from(elements.len())?);
        out.put_i32(1);
    }

    for element in elements {
        let at = out.len();

        out.put_i32(0);

        let len = match Param(element).to_sql(member, out)? {
            IsNull::Yes => -1,
            IsNull::No => i32::try_from(out.len() - at - 4)?,
        };

        out[at..at + 4].copy_from_slice(&len.to_be_bytes());
    }

    Ok(IsNull::No)
}

/// An array value read from the wire, borrowed from the row.
pub(crate) struct ArrayBytes<'a>(&'a [u8]);

impl<'a> FromSql<'a> for ArrayBytes<'a> {
    fn from_sql(_: &Type, raw: &'a [u8]) -> Result<Self, BoxError> {
        Ok(Self(raw))
    }

    fn accepts(ty: &Type) -> bool {
        matches!(ty.kind(), Kind::Array(_))
    }
}

/// Reads `array`, a value of `ty`, as one of `custom`, whose elements are
/// read as its element type. An array of more than one dimension is
/// [`ReadError::Dimensions`].
pub(crate) fn read(
    custom: &'static CustomType,
    ty: &Type,
    array: ArrayBytes<'_>,
) -> Result<Value, ReadError> {
    let (Kind::Array(member), Some(want)) = (ty.kind(), custom.element()) else {
        return Err(ReadError::Mismatch(ty.name().to_owned()));
    };
    let mut cursor = Cursor(array.0);
    let dimensions = cursor.u32()?;

    cursor.i32()?;
    cursor.i32()?;

    let len = match dimensions {
        0 => 0,
        1 => {
            let len = usize::try_from(cursor.i32()?).map_err(|_| MalformedArray::Length)?;

            cursor.i32()?;

            len
        }
        n => return Err(ReadError::Dimensions(n)),
    };
    let elements = (0..len)
        .map(|_| {
            let raw = cursor.element()?;

            decode(member, raw, want)
        })
        .collect::<Result<_, _>>()?;

    Ok(Value::Array(ArrayValue::new(custom, elements)))
}

/// The unread rest of an array value.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    /// The next `n` bytes.
    fn take(&mut self, n: usize) -> Result<&'a [u8], MalformedArray> {
        if self.0.len() < n {
            return Err(MalformedArray::Truncated);
        }

        let (head, rest) = self.0.split_at(n);

        self.0 = rest;

        Ok(head)
    }

    /// The next big-endian `i32`.
    fn i32(&mut self) -> Result<i32, MalformedArray> {
        let bytes = self.take(4)?;

        Ok(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// The next `i32`, which can't be negative.
    fn u32(&mut self) -> Result<u32, MalformedArray> {
        u32::try_from(self.i32()?).map_err(|_| MalformedArray::Length)
    }

    /// The next element: its bytes, or `None` for a `NULL`.
    fn element(&mut self) -> Result<Option<&'a [u8]>, MalformedArray> {
        match self.i32()? {
            -1 => Ok(None),
            len => {
                let len = usize::try_from(len).map_err(|_| MalformedArray::Length)?;

                self.take(len).map(Some)
            }
        }
    }
}

/// How an array value from the server is not one PostgreSQL writes.
#[must_use]
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MalformedArray {
    /// The value ends before its last element does.
    Truncated,
    /// A count or a length is negative.
    Length,
}

impl fmt::Display for MalformedArray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MalformedArray::Truncated => "the array ends early",
            MalformedArray::Length => "the array has a negative length",
        })
    }
}

impl StdError for MalformedArray {}

impl From<MalformedArray> for ReadError {
    fn from(malformed: MalformedArray) -> Self {
        ReadError::MalformedArray(malformed)
    }
}

/// Why an array parameter could not be written.
#[must_use]
#[non_exhaustive]
#[derive(Debug)]
pub enum ArrayWriteError {
    /// The server expects a value of this type, which is no array.
    NotArray(Type),
}

impl fmt::Display for ArrayWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArrayWriteError::NotArray(ty) => write!(f, "cannot bind an array as {ty}"),
        }
    }
}

impl StdError for ArrayWriteError {}

#[cfg(test)]
mod tests;
