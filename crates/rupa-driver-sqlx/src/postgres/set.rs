//! Sets as PostgreSQL's `BIT(64)`: the number of bits, then the bits, the
//! set's bit 0 leftmost.

use rupa_sql::wire::{BitsError, decode_bit64, encode_bit64};
use sqlx::encode::IsNull;
use sqlx::postgres::types::Oid as PgOid;
use sqlx::postgres::{PgArgumentBuffer, PgTypeInfo, PgValueRef};
use sqlx::{Decode, Encode, Postgres, Type, TypeInfo as _};

use super::oid::Oid;
use crate::backend::BoxDynError;

/// A set's bits, or a `NULL` set, bound as a `bit` string.
pub(super) struct Param(pub(super) Option<u64>);

impl Type<Postgres> for Param {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(PgOid(Oid::Bit as u32))
    }
}

impl Encode<'_, Postgres> for Param {
    fn encode_by_ref(&self, out: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        match self.0 {
            Some(bits) => Ok(write(bits, out)),
            None => Ok(IsNull::Yes),
        }
    }
}

/// Writes a set's `bits` as a `bit` string of 64 bits: a parameter's value
/// or a composite's field.
pub(super) fn write(bits: u64, out: &mut PgArgumentBuffer) -> IsNull {
    out.extend_from_slice(&encode_bit64(bits));

    IsNull::No
}

/// A set's bits read from a `bit` string of at most 64 bits.
pub(super) struct Bits(pub(super) u64);

impl Type<Postgres> for Bits {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(PgOid(Oid::Bit as u32))
    }

    fn compatible(ty: &PgTypeInfo) -> bool {
        matches!(ty.name(), "BIT" | "VARBIT")
    }
}

impl Decode<'_, Postgres> for Bits {
    fn decode(value: PgValueRef<'_>) -> Result<Self, BoxDynError> {
        Ok(Self(read(value.as_bytes()?)?))
    }
}

/// The set's bits in `bytes`, a bit string of at most 64 bits.
fn read(bytes: &[u8]) -> Result<u64, MalformedBits> {
    decode_bit64(bytes).map_err(|e| match e {
        BitsError::TooLong => MalformedBits::TooLong,
        BitsError::Truncated => MalformedBits::Truncated,
        BitsError::Length => MalformedBits::Length,
    })
}

/// How a bit string from the server holds no set. It reaches a caller as
/// the source of a `RowError::Read`.
#[must_use]
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MalformedBits {
    /// It has more than a set's 64 bits.
    #[error("a bit string of more than 64 bits holds no set")]
    TooLong,
    /// The value ends before its bits do, or before its length.
    #[error("the bit string ends early")]
    Truncated,
    /// Its length is negative.
    #[error("the bit string has a negative length")]
    Length,
}

#[cfg(test)]
mod tests;
