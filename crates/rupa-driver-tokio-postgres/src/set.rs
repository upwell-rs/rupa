//! Sets as PostgreSQL's `BIT(64)`: the number of bits, then the bits, the
//! set's bit 0 leftmost.

use std::error::Error as StdError;
use std::fmt;

use bytes::{BufMut, BytesMut};
use postgres_types::{FromSql, IsNull, Type};
use rupa_core::custom::LabelSet;

use crate::decode::{BoxError, ReadError};

/// The bits a set column holds.
const BITS: i32 = 64;

/// Writes `set` as a value of `ty`, a bit string.
pub(crate) fn write(set: &LabelSet, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxError> {
    if !matches!(*ty, Type::BIT | Type::VARBIT) {
        return Err(Box::new(SetWriteError::NotBits(ty.clone())));
    }

    out.put_i32(BITS);
    out.put_u64(set.bits().reverse_bits());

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
    let (len, packed) = bits
        .0
        .split_first_chunk::<4>()
        .ok_or(MalformedBits::Truncated)?;
    let len = usize::try_from(i32::from_be_bytes(*len)).map_err(|_| MalformedBits::Length)?;
    let mut word = [0; 8];

    if len > word.len() * 8 || packed.len() > word.len() {
        return Err(MalformedBits::TooLong.into());
    }

    if packed.len() * 8 < len {
        return Err(MalformedBits::Truncated.into());
    }

    word[..packed.len()].copy_from_slice(packed);

    Ok(u64::from_be_bytes(word).reverse_bits())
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
