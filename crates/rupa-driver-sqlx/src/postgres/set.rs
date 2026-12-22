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
        let Some(bits) = self.0 else {
            return Ok(IsNull::Yes);
        };

        out.extend_from_slice(&BITS.to_be_bytes());
        out.extend_from_slice(&bits.reverse_bits().to_be_bytes());

        Ok(IsNull::No)
    }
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
        let bytes = value.as_bytes()?;
        let (len, packed) = bytes.split_first_chunk::<4>().ok_or(BitsTooLong)?;
        let mut word = [0; 8];

        if !(0..=BITS).contains(&i32::from_be_bytes(*len)) || packed.len() > word.len() {
            return Err(BitsTooLong.into());
        }

        word[..packed.len()].copy_from_slice(packed);

        Ok(Self(u64::from_be_bytes(word).reverse_bits()))
    }
}

/// A bit string longer than a set's 64 bits. It reaches a caller as the
/// source of a `RowError::Read`.
#[non_exhaustive]
#[must_use]
#[derive(Debug, thiserror::Error)]
#[error("a bit string of more than 64 bits holds no set")]
pub struct BitsTooLong;
