//! Values read from PostgreSQL's binary format, as a column or as a field of
//! a composite: the same conversions either way.

use std::error::Error as StdError;
use std::fmt;

use postgres_types::{FromSql, Type, WrongType};
use rupa_core::custom::FieldMismatch;
use rupa_core::{RowError, SqlType, Value};

use crate::array::{self, ArrayBytes, MalformedArray};
use crate::composite::{self, Malformed, Record};
use crate::custom::{LabelText, base_type};
use crate::set::{self, Bits, MalformedBits};

/// A boxed error of `postgres-types`.
pub(crate) type BoxError = Box<dyn StdError + Sync + Send>;

/// Why a value could not be read as the type it was read as. It reaches a
/// caller as the source of a `RowError::Read`; a type mismatch, an integer
/// out of range, a missing feature and fields that differ are `RowError`
/// variants of their own instead.
#[must_use]
#[non_exhaustive]
#[derive(Debug)]
pub enum ReadError {
    /// The value's type is never read as the one asked for.
    Mismatch(String),
    /// An integer does not fit the width asked for.
    OutOfRange(i64),
    /// The type needs a cargo feature the driver was built without.
    #[cfg(not(all(feature = "chrono", feature = "uuid", feature = "decimal")))]
    NotEnabled(SqlType),
    /// The database's composite type has other fields than the Rust one.
    Fields(FieldMismatch),
    /// A field of a composite value could not be read.
    Field {
        /// The field's name.
        name: &'static str,
        /// Why.
        source: Box<ReadError>,
    },
    /// The server sent a composite value that is not one of its type's.
    Malformed(Malformed),
    /// The array has more than one dimension, which no `Vec` holds.
    Dimensions(u32),
    /// The server sent an array value that is not one of its type's.
    MalformedArray(MalformedArray),
    /// The server sent a bit string that holds no set.
    MalformedBits(MalformedBits),
    /// `postgres-types` could not read the value.
    Library(BoxError),
}

impl ReadError {
    /// The error of column `index`, read as `want`. A composite whose fields
    /// differ is that, however deep it is nested.
    pub(crate) fn into_row_error(self, index: usize, want: SqlType) -> RowError {
        match self.into_fields() {
            Ok(fields) => RowError::fields(index, fields),
            Err(ReadError::Mismatch(found)) => RowError::mismatch(index, want, found),
            Err(ReadError::OutOfRange(value)) => RowError::out_of_range(index, want, value),
            Err(ReadError::Dimensions(dimensions)) => RowError::dimensions(index, dimensions),
            #[cfg(not(all(feature = "chrono", feature = "uuid", feature = "decimal")))]
            Err(ReadError::NotEnabled(ty)) => RowError::not_enabled(ty),
            Err(other) => RowError::read(index, want, other),
        }
    }

    /// The fields that differ, when that is the cause, however deep; this
    /// error otherwise.
    fn into_fields(self) -> Result<FieldMismatch, Self> {
        match self {
            ReadError::Fields(fields) => Ok(fields),
            ReadError::Field { source, .. } if source.fields().is_some() => source.into_fields(),
            other => Err(other),
        }
    }

    /// The fields that differ, when that is the cause.
    fn fields(&self) -> Option<&FieldMismatch> {
        match self {
            ReadError::Fields(fields) => Some(fields),
            ReadError::Field { source, .. } => source.fields(),
            _ => None,
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Mismatch(found) => write!(f, "a value of {found} is never read so"),
            ReadError::OutOfRange(value) => write!(f, "{value} does not fit"),
            #[cfg(not(all(feature = "chrono", feature = "uuid", feature = "decimal")))]
            ReadError::NotEnabled(ty) => {
                write!(
                    f,
                    "{ty:?} values need the `{}` feature",
                    ty.feature().unwrap_or("?")
                )
            }
            ReadError::Fields(fields) => fields.fmt(f),
            ReadError::Field { name, .. } => write!(f, "cannot read the field `{name}`"),
            ReadError::Malformed(malformed) => malformed.fmt(f),
            ReadError::Dimensions(n) => write!(f, "an array of {n} dimensions"),
            ReadError::MalformedArray(malformed) => malformed.fmt(f),
            ReadError::MalformedBits(malformed) => malformed.fmt(f),
            ReadError::Library(e) => e.fmt(f),
        }
    }
}

impl StdError for ReadError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            ReadError::Field { source, .. } => Some(source.as_ref()),
            ReadError::Fields(fields) => fields.source(),
            ReadError::Library(e) => e.source(),
            _ => None,
        }
    }
}

/// The value of a column or a field, as it is on the wire: its bytes, or
/// `None` for a `NULL`. Accepts every type.
pub(crate) struct Raw<'a>(pub(crate) Option<&'a [u8]>);

impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(_: &Type, raw: &'a [u8]) -> Result<Self, BoxError> {
        Ok(Self(Some(raw)))
    }

    fn from_sql_null(_: &Type) -> Result<Self, BoxError> {
        Ok(Self(None))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

/// `raw`, a value of `ty` or `NULL`, read as a `T` that takes `ty`.
fn get<'a, T: FromSql<'a>>(ty: &Type, raw: Option<&'a [u8]>) -> Result<Option<T>, ReadError> {
    if !T::accepts(ty) {
        return Err(ReadError::Library(Box::new(WrongType::new::<T>(
            ty.clone(),
        ))));
    }

    <Option<T>>::from_sql_nullable(ty, raw).map_err(ReadError::Library)
}

/// Reads `raw`, a value of `ty` or `NULL`, as `want`, converting from `ty`
/// where that is lossless (integer widening, or narrowing when the value
/// fits). A domain is read as the type it is over.
pub(crate) fn decode(ty: &Type, raw: Option<&[u8]>, want: SqlType) -> Result<Value, ReadError> {
    let ty = base_type(ty);
    let null = Value::Null(want);
    macro_rules! get {
        ($t:ty) => {
            get::<$t>(ty, raw)?
        };
    }

    Ok(match want {
        SqlType::Bool => get!(bool).map_or(null, Value::Bool),
        SqlType::I16 | SqlType::I32 | SqlType::I64 => {
            let n: Option<i64> = match *ty {
                Type::INT2 => get!(i16).map(i64::from),
                Type::INT4 => get!(i32).map(i64::from),
                Type::INT8 => get!(i64),
                _ => return Err(ReadError::Mismatch(ty.name().to_owned())),
            };

            match n {
                None => null,
                Some(n) => Value::narrowed(n, want).ok_or(ReadError::OutOfRange(n))?,
            }
        }
        SqlType::F32 => get!(f32).map_or(null, Value::F32),
        SqlType::F64 => match *ty {
            Type::FLOAT4 => get!(f32).map_or(null, |v| Value::F64(f64::from(v))),
            _ => get!(f64).map_or(null, Value::F64),
        },
        SqlType::Text => get!(String).map_or(null, Value::Text),
        SqlType::Bytes => get!(Vec<u8>).map_or(null, |b| Value::Bytes(b.into())),
        #[cfg(feature = "uuid")]
        SqlType::Uuid => get!(uuid::Uuid).map_or(null, Value::Uuid),
        #[cfg(feature = "chrono")]
        SqlType::Date => get!(chrono::NaiveDate).map_or(null, Value::Date),
        #[cfg(feature = "chrono")]
        SqlType::Time => get!(chrono::NaiveTime).map_or(null, Value::Time),
        #[cfg(feature = "chrono")]
        SqlType::Timestamp => get!(chrono::NaiveDateTime).map_or(null, Value::Timestamp),
        #[cfg(feature = "chrono")]
        SqlType::TimestampTz => {
            get!(chrono::DateTime<chrono::Utc>).map_or(null, Value::TimestampTz)
        }
        SqlType::Json => get!(serde_json::Value).map_or(null, Value::Json),
        SqlType::Custom(custom) if custom.is_composite() => match get!(Record<'_>) {
            Some(record) => composite::read(custom, ty, record)?,
            None => null,
        },
        SqlType::Custom(custom) if custom.is_array() => match get!(ArrayBytes<'_>) {
            Some(array) => array::read(custom, ty, array)?,
            None => null,
        },
        SqlType::Custom(custom) if custom.is_set() => match get!(Bits<'_>) {
            Some(bits) => Value::I64(set::read(bits)?.cast_signed()),
            None => null,
        },
        SqlType::Custom(custom) => {
            get!(LabelText<'_>).map_or(null, |label| custom.read_text(label.0))
        }
        #[cfg(feature = "decimal")]
        SqlType::Decimal => get!(rust_decimal::Decimal).map_or(null, Value::Decimal),
        #[cfg(not(all(feature = "chrono", feature = "uuid", feature = "decimal")))]
        other => return Err(ReadError::NotEnabled(other)),
    })
}
