//! Sets as PostgreSQL's `BIT(64)`: the number of bits, then the bits, the
//! set's bit 0 leftmost.

use sqlx::encode::IsNull;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{PgArgumentBuffer, PgTypeInfo, PgValueRef};
use sqlx::{Decode, Encode, Postgres, Type, TypeInfo as _};

use crate::backend::BoxDynError;

/// The bits a set column holds.
const BITS: i32 = 64;

/// PostgreSQL's `bit`.
const BIT: u32 = 1560;

/// A set's bits, or a `NULL` set, bound as a `bit` string.
pub(super) struct Param(pub(super) Option<u64>);

impl Type<Postgres> for Param {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(Oid(BIT))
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
    out.extend_from_slice(&BITS.to_be_bytes());
    out.extend_from_slice(&bits.reverse_bits().to_be_bytes());

    IsNull::No
}

/// A set's bits read from a `bit` string of at most 64 bits.
pub(super) struct Bits(pub(super) u64);

impl Type<Postgres> for Bits {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(Oid(BIT))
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
    let (len, packed) = bytes
        .split_first_chunk::<4>()
        .ok_or(MalformedBits::Truncated)?;
    let len = usize::try_from(i32::from_be_bytes(*len)).map_err(|_| MalformedBits::Length)?;
    let mut word = [0; 8];

    if len > word.len() * 8 || packed.len() > word.len() {
        return Err(MalformedBits::TooLong);
    }

    if packed.len() * 8 < len {
        return Err(MalformedBits::Truncated);
    }

    word[..packed.len()].copy_from_slice(packed);

    Ok(u64::from_be_bytes(word).reverse_bits())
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
