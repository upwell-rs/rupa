//! A cursor's bytes and their URL-safe text.
//!
//! ```text
//! version (1) | fingerprint (8) | key count (1) | keys.. | checksum (4)
//! key: 0 (NULL), or a type code and the value's bytes, big-endian
//! ```
//!
//! The text is base64url without padding. The checksum is the low 32 bits
//! of the FNV-1a hash of everything before it: it catches altered and
//! truncated cursors, not forged ones. The values are a position, not a
//! secret, and they are always bound as parameters.

use bytes::Bytes;

use crate::value::{SqlType, Value};

use super::CursorError;

const VERSION: u8 = 1;
const NULL: u8 = 0;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// FNV-1a, 64 bits: a hash that is the same on every build and platform.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fnv(u64);

impl Fnv {
    pub(super) const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub(super) fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub(super) fn finish(self) -> u64 {
        self.0
    }
}

/// The type code a cursor writes for `ty`. JSON and enums have none, as they
/// have no order every backend shares.
pub(super) fn type_code(ty: SqlType) -> Result<u8, CursorError> {
    Ok(match ty {
        SqlType::Bool => 1,
        SqlType::I16 => 2,
        SqlType::I32 => 3,
        SqlType::I64 => 4,
        SqlType::F32 => 5,
        SqlType::F64 => 6,
        SqlType::Text => 7,
        SqlType::Bytes => 8,
        SqlType::Uuid => 9,
        SqlType::Date => 10,
        SqlType::Time => 11,
        SqlType::Timestamp => 12,
        SqlType::TimestampTz => 13,
        SqlType::Decimal => 14,
        SqlType::Json => return Err(CursorError::JsonKey),
        SqlType::Custom(ty) if ty.is_composite() => return Err(CursorError::CompositeKey),
        SqlType::Custom(ty) if ty.is_array() || ty.is_set() => {
            return Err(CursorError::CollectionKey);
        }
        SqlType::Custom(_) => return Err(CursorError::EnumKey),
    })
}

/// `fingerprint` and `values` as cursor text.
pub(super) fn encode(fingerprint: u64, values: &[Value]) -> Result<String, CursorError> {
    let count = u8::try_from(values.len()).map_err(|_| CursorError::TooManyKeys)?;
    let mut bytes = vec![VERSION];

    bytes.extend_from_slice(&fingerprint.to_be_bytes());
    bytes.push(count);

    for value in values {
        write_value(&mut bytes, value)?;
    }

    let mut hash = Fnv::new();

    hash.write(&bytes);
    bytes.extend_from_slice(&(hash.finish() as u32).to_be_bytes());

    Ok(base64(&bytes))
}

/// The fingerprint and values of cursor text, each value of the type its
/// code names (a `NULL` typed as `Bool` until checked against its key).
pub(super) fn decode(text: &str) -> Result<(u64, Vec<Value>), CursorError> {
    let bytes = unbase64(text)?;
    let (body, checksum) = bytes
        .split_last_chunk::<4>()
        .ok_or(CursorError::Malformed)?;
    let mut hash = Fnv::new();

    hash.write(body);

    if (hash.finish() as u32).to_be_bytes() != *checksum {
        return Err(CursorError::Malformed);
    }

    let mut reader = Reader(body);
    let version = reader.byte()?;

    if version != VERSION {
        return Err(CursorError::Version(version));
    }

    let fingerprint = u64::from_be_bytes(reader.array()?);
    let count = reader.byte()?;
    let values = (0..count)
        .map(|_| read_value(&mut reader))
        .collect::<Result<Vec<_>, _>>()?;

    if !reader.0.is_empty() {
        return Err(CursorError::Malformed);
    }

    Ok((fingerprint, values))
}

fn write_value(out: &mut Vec<u8>, value: &Value) -> Result<(), CursorError> {
    let code = match value {
        Value::Null(_) => NULL,
        other => type_code(other.sql_type())?,
    };

    out.push(code);

    match value {
        Value::Null(_) => {}
        Value::Bool(b) => out.push(u8::from(*b)),
        Value::I16(n) => out.extend_from_slice(&n.to_be_bytes()),
        Value::I32(n) => out.extend_from_slice(&n.to_be_bytes()),
        Value::I64(n) => out.extend_from_slice(&n.to_be_bytes()),
        Value::F32(n) => out.extend_from_slice(&n.to_bits().to_be_bytes()),
        Value::F64(n) => out.extend_from_slice(&n.to_bits().to_be_bytes()),
        Value::Text(s) => write_bytes(out, s.as_bytes())?,
        Value::Bytes(b) => write_bytes(out, b)?,
        #[cfg(feature = "uuid")]
        Value::Uuid(u) => out.extend_from_slice(u.as_bytes()),
        #[cfg(feature = "chrono")]
        Value::Date(d) => {
            out.extend_from_slice(&chrono::Datelike::num_days_from_ce(d).to_be_bytes())
        }
        #[cfg(feature = "chrono")]
        Value::Time(t) => {
            out.extend_from_slice(&chrono::Timelike::num_seconds_from_midnight(t).to_be_bytes());
            out.extend_from_slice(&chrono::Timelike::nanosecond(t).to_be_bytes());
        }
        #[cfg(feature = "chrono")]
        Value::Timestamp(t) => write_instant(out, t.and_utc()),
        #[cfg(feature = "chrono")]
        Value::TimestampTz(t) => write_instant(out, *t),
        #[cfg(feature = "decimal")]
        Value::Decimal(d) => out.extend_from_slice(&d.serialize()),
        Value::Json(_) => return Err(CursorError::JsonKey),
        Value::Enum(_) => return Err(CursorError::EnumKey),
        Value::Composite(_) => return Err(CursorError::CompositeKey),
        Value::Array(_) | Value::Set(_) => return Err(CursorError::CollectionKey),
    }

    Ok(())
}

fn write_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), CursorError> {
    let len = u32::try_from(bytes.len()).map_err(|_| CursorError::TooManyKeys)?;

    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);

    Ok(())
}

#[cfg(feature = "chrono")]
fn write_instant(out: &mut Vec<u8>, t: chrono::DateTime<chrono::Utc>) {
    out.extend_from_slice(&t.timestamp().to_be_bytes());
    out.extend_from_slice(&t.timestamp_subsec_nanos().to_be_bytes());
}

/// The unread rest of a cursor's bytes.
struct Reader<'bytes>(&'bytes [u8]);

impl<'bytes> Reader<'bytes> {
    fn take(&mut self, n: usize) -> Result<&'bytes [u8], CursorError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(CursorError::Malformed)?;

        self.0 = rest;

        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], CursorError> {
        let bytes = self.take(N)?;

        Ok(bytes.try_into().expect("`take` returns N bytes"))
    }

    fn byte(&mut self) -> Result<u8, CursorError> {
        Ok(self.array::<1>()?[0])
    }

    fn sized(&mut self) -> Result<&'bytes [u8], CursorError> {
        let len = u32::from_be_bytes(self.array()?);

        self.take(usize::try_from(len).map_err(|_| CursorError::Malformed)?)
    }
}

fn read_value(reader: &mut Reader<'_>) -> Result<Value, CursorError> {
    let code = reader.byte()?;

    Ok(match code {
        NULL => Value::Null(SqlType::Bool),
        1 => Value::Bool(match reader.byte()? {
            0 => false,
            1 => true,
            _ => return Err(CursorError::Malformed),
        }),
        2 => Value::I16(i16::from_be_bytes(reader.array()?)),
        3 => Value::I32(i32::from_be_bytes(reader.array()?)),
        4 => Value::I64(i64::from_be_bytes(reader.array()?)),
        5 => Value::F32(f32::from_bits(u32::from_be_bytes(reader.array()?))),
        6 => Value::F64(f64::from_bits(u64::from_be_bytes(reader.array()?))),
        7 => Value::Text(
            std::str::from_utf8(reader.sized()?)
                .map_err(|_| CursorError::Malformed)?
                .to_owned(),
        ),
        8 => Value::Bytes(Bytes::copy_from_slice(reader.sized()?)),
        #[cfg(feature = "uuid")]
        9 => Value::Uuid(uuid::Uuid::from_bytes(reader.array()?)),
        #[cfg(feature = "chrono")]
        10 => Value::Date(
            chrono::NaiveDate::from_num_days_from_ce_opt(i32::from_be_bytes(reader.array()?))
                .ok_or(CursorError::Malformed)?,
        ),
        #[cfg(feature = "chrono")]
        11 => Value::Time(
            chrono::NaiveTime::from_num_seconds_from_midnight_opt(
                u32::from_be_bytes(reader.array()?),
                u32::from_be_bytes(reader.array()?),
            )
            .ok_or(CursorError::Malformed)?,
        ),
        #[cfg(feature = "chrono")]
        12 => Value::Timestamp(read_instant(reader)?.naive_utc()),
        #[cfg(feature = "chrono")]
        13 => Value::TimestampTz(read_instant(reader)?),
        #[cfg(feature = "decimal")]
        14 => Value::Decimal(rust_decimal::Decimal::deserialize(reader.array()?)),
        _ => return Err(CursorError::Malformed),
    })
}

#[cfg(feature = "chrono")]
fn read_instant(reader: &mut Reader<'_>) -> Result<chrono::DateTime<chrono::Utc>, CursorError> {
    let seconds = i64::from_be_bytes(reader.array()?);
    let nanos = u32::from_be_bytes(reader.array()?);

    chrono::DateTime::from_timestamp(seconds, nanos).ok_or(CursorError::Malformed)
}

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);

    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));

        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }

    out
}

fn unbase64(text: &str) -> Result<Vec<u8>, CursorError> {
    let sextet = |c: u8| {
        ALPHABET
            .iter()
            .position(|a| *a == c)
            .map(|p| p as u32)
            .ok_or(CursorError::Malformed)
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);

    for chunk in text.as_bytes().chunks(4) {
        if chunk.len() == 1 {
            return Err(CursorError::Malformed);
        }

        let mut n = 0u32;

        for (i, c) in chunk.iter().enumerate() {
            n |= sextet(*c)? << (18 - 6 * i);
        }

        for i in 0..chunk.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }

    Ok(out)
}
