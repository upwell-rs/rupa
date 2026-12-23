//! Sets as PostgreSQL's `BIT(64)`: the number of bits, then the bits, the
//! set's bit 0 leftmost.

use std::error::Error as StdError;
use std::fmt;

use bytes::{BufMut, BytesMut};
use postgres_types::{FromSql, IsNull, Type};
use rupa_core::custom::LabelSet;
use rupa_sql::wire::{BitsError, decode_bit64, encode_bit64};

use crate::decode::{BoxError, ReadError};

/// Writes `set` as a value of `ty`, a bit string.
pub(crate) fn write(set: &LabelSet, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxError> {
    if !matches!(*ty, Type::BIT | Type::VARBIT) {
        return Err(Box::new(SetWriteError::NotBits(ty.clone())));
    }

    out.put_slice(&encode_bit64(set.bits()));

    Ok(IsNull::No)
}

/// A bit string read from the wire, borrowed from the row.
pub(crate) struct Bits<'a>(&'a [u8]);

impl<'a> FromSql<'a> for Bits<'a> {
    fn from_sql(_: &Type, raw: &'a [u8]) -> Result<Self, BoxError> {
        Ok(Self(raw))
    }

    fn accepts(ty: &Type) -> bool {
        matches!(*ty, Type::BIT | Type::VARBIT)
    }
}

/// The set's bits in `bits`, a bit string of at most 64 bits; a longer one
/// holds no set.
pub(crate) fn read(bits: Bits<'_>) -> Result<u64, ReadError> {
    let read = decode_bit64(bits.0).map_err(|e| match e {
        BitsError::TooLong => MalformedBits::TooLong,
        BitsError::Truncated => MalformedBits::Truncated,
        BitsError::Length => MalformedBits::Length,
    });

    Ok(read?)
}

/// How a bit string from the server holds no set.
#[must_use]
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MalformedBits {
    /// It has more than a set's 64 bits.
    TooLong,
    /// The value ends before its bits do, or before its length.
    Truncated,
    /// Its length is negative.
    Length,
}

impl fmt::Display for MalformedBits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MalformedBits::TooLong => "a bit string of more than 64 bits holds no set",
            MalformedBits::Truncated => "the bit string ends early",
            MalformedBits::Length => "the bit string has a negative length",
        })
    }
}

impl StdError for MalformedBits {}

impl From<MalformedBits> for ReadError {
    fn from(malformed: MalformedBits) -> Self {
        ReadError::MalformedBits(malformed)
    }
}

/// Why a set parameter could not be written.
#[must_use]
#[non_exhaustive]
#[derive(Debug)]
pub enum SetWriteError {
    /// The server expects a value of this type, which is no bit string.
    NotBits(Type),
}

impl fmt::Display for SetWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SetWriteError::NotBits(ty) => write!(f, "cannot bind a set as {ty}"),
        }
    }
}

impl StdError for SetWriteError {}

#[cfg(test)]
mod tests;
