//! The pieces of PostgreSQL's binary format that both PostgreSQL drivers
//! read and write: a set's `bit` string, an array's header and a value
//! prefixed by its length. Not public API.

use std::num::TryFromIntError;

use rupa_core::__deps::bytes::BufMut;

/// The bits a set column holds.
const BITS: i32 = 64;

/// How a bit string holds no set. Deliberately exhaustive, so each driver
/// maps every variant to an error of its own and a new one cannot go
/// unnoticed.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitsError {
    /// It has more than a set's 64 bits.
    TooLong,
    /// The value ends before its bits do, or before its length.
    Truncated,
    /// Its length is negative.
    Length,
}

/// A set's `bits` as a `bit` string of 64 bits: the number of bits, then the
/// bits, the set's bit 0 leftmost.
pub fn encode_bit64(bits: u64) -> [u8; 12] {
    let mut out = [0; 12];

    out[..4].copy_from_slice(&BITS.to_be_bytes());
    out[4..].copy_from_slice(&bits.reverse_bits().to_be_bytes());

    out
}

/// The set's bits in `bytes`, a bit string of at most 64 bits.
pub fn decode_bit64(bytes: &[u8]) -> Result<u64, BitsError> {
    let (len, packed) = bytes.split_first_chunk::<4>().ok_or(BitsError::Truncated)?;
    let len = usize::try_from(i32::from_be_bytes(*len)).map_err(|_| BitsError::Length)?;
    let mut word = [0; 8];

    if len > word.len() * 8 || packed.len() > word.len() {
        return Err(BitsError::TooLong);
    }

    if packed.len() * 8 < len {
        return Err(BitsError::Truncated);
    }

    word[..packed.len()].copy_from_slice(packed);

    Ok(u64::from_be_bytes(word).reverse_bits())
}

/// Writes what precedes the elements of an array of `len` elements of the
/// type `element`, in one dimension: the number of dimensions, none for an
/// empty array, whether an element is `NULL`, the element type, then the
/// dimension's length and lower bound.
pub fn array_header(
    out: &mut impl BufMut,
    element: u32,
    len: usize,
    nulls: bool,
) -> Result<(), TryFromIntError> {
    out.put_i32(i32::from(len != 0));
    out.put_i32(i32::from(nulls));
    out.put_u32(element);

    if len != 0 {
        out.put_i32(i32::try_from(len)?);
        out.put_i32(1);
    }

    Ok(())
}

/// Reserves the length that precedes a value, for [`end_value`] to set once
/// the value is written; where the length is.
pub fn begin_value(out: &mut (impl BufMut + AsRef<[u8]>)) -> usize {
    let at = out.as_ref().len();

    out.put_i32(0);

    at
}

/// Sets the length reserved at `at` to that of everything written after it,
/// or to `-1` for a `NULL`.
pub fn end_value(out: &mut [u8], at: usize, null: bool) -> Result<(), TryFromIntError> {
    let len = match null {
        true => -1,
        false => i32::try_from(out.len() - at - 4)?,
    };

    out[at..at + 4].copy_from_slice(&len.to_be_bytes());

    Ok(())
}
