//! Sets as PostgreSQL's `BIT(64)`: the number of bits, then the bits, the
//! set's bit 0 leftmost.

use bytes::{BufMut, BytesMut};
use postgres_types::{FromSql, IsNull, Type};
use rupa_core::custom::LabelSet;

use crate::decode::{BoxError, ReadError};

/// The bits a set column holds.
const BITS: i32 = 64;

/// Writes `set` as a value of `ty`, a bit string.
pub(crate) fn write(set: &LabelSet, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxError> {
    if !matches!(*ty, Type::BIT | Type::VARBIT) {
        return Err(format!("cannot bind a set as {ty}").into());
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
pub(crate) fn read(bits: Bits<'_>, ty: &Type) -> Result<u64, ReadError> {
    let mismatch = || ReadError::Mismatch(ty.name().to_owned());
    let (len, packed) = bits.0.split_first_chunk::<4>().ok_or_else(mismatch)?;
    let len = i32::from_be_bytes(*len);
    let mut word = [0; 8];

    if !(0..=BITS).contains(&len) || packed.len() > word.len() {
        return Err(mismatch());
    }

    word[..packed.len()].copy_from_slice(packed);

    Ok(u64::from_be_bytes(word).reverse_bits())
}
