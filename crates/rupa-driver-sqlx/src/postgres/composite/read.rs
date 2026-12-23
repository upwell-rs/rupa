//! Composite values read by their types in the database, then converted to
//! the Rust type's fields.

use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use rupa_core::custom::{ArrayValue, CompositeValue, CustomType, FieldMismatch};
use rupa_core::{SqlType, Value};
use sqlx::postgres::types::{Oid as PgOid, PgRecordDecoder};
use sqlx::postgres::{PgHasArrayType, PgTypeInfo, PgTypeKind, PgValueFormat, PgValueRef};
use sqlx::{Decode, Postgres, Type, TypeInfo as _, ValueRef as _};

use crate::backend::BoxDynError;
use crate::postgres::array::too_many_dimensions;
use crate::postgres::oid::Oid;
use crate::postgres::set::Bits;

/// A value read by its type in the database, before it is converted to the
/// type the Rust field has.
#[derive(Debug)]
pub(in crate::postgres) enum Decoded {
    /// A value of a type other than a composite, an array or a bit string;
    /// an enum's label is text.
    Value(Value),
    /// The bits of a bit string, a set's.
    Bits(u64),
    /// An array of one dimension: its elements, each by its type.
    Array(Vec<Decoded>),
    /// A composite value: its type's fields, as sqlx describes them, and
    /// their values.
    Record {
        /// The fields' names and types.
        fields: Arc<[(String, PgTypeInfo)]>,
        /// The fields' values, in their order.
        values: Vec<Decoded>,
    },
}

impl Type<Postgres> for Decoded {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_name("record")
    }

    fn compatible(_: &PgTypeInfo) -> bool {
        true
    }
}

impl Decode<'_, Postgres> for Decoded {
    fn decode(value: PgValueRef<'_>) -> Result<Self, BoxDynError> {
        if value.is_null() {
            return Ok(Decoded::Value(Value::Null(SqlType::Text)));
        }

        if value.format() == PgValueFormat::Text {
            return Err(FieldReadError::TextFormat.into());
        }

        let info = value.type_info().into_owned();
        let base = base(&info);

        if let PgTypeKind::Composite(fields) = base.kind() {
            let fields = Arc::clone(fields);
            let mut record = PgRecordDecoder::new(value)?;
            let values = fields
                .iter()
                .map(|_| record.try_decode::<Decoded>())
                .collect::<Result<_, _>>()?;

            return Ok(Decoded::Record { fields, values });
        }

        if let PgTypeKind::Array(_) = base.kind() {
            if let Some(dimensions) = too_many_dimensions(value.as_bytes()?) {
                return Err(FieldReadError::Dimensions(dimensions).into());
            }

            return Vec::<Decoded>::decode(value).map(Decoded::Array);
        }

        if let Some(Oid::Bit | Oid::Varbit) = builtin(base) {
            return Bits::decode(value).map(|bits| Decoded::Bits(bits.0));
        }

        scalar(value, base).map(Decoded::Value)
    }
}

/// An array of values read by their types: one of any element type.
impl PgHasArrayType for Decoded {
    fn array_type_info() -> PgTypeInfo {
        PgTypeInfo::with_name("anyarray")
    }

    fn array_compatible(ty: &PgTypeInfo) -> bool {
        matches!(ty.kind(), PgTypeKind::Array(_))
    }
}

/// The type `info` stores: a domain's base type, or `info`.
fn base(mut info: &PgTypeInfo) -> &PgTypeInfo {
    while let PgTypeKind::Domain(base) = info.kind() {
        info = base;
    }

    info
}

/// The built-in type `info` is, if it is one.
fn builtin(info: &PgTypeInfo) -> Option<Oid> {
    info.oid().and_then(|PgOid(oid)| Oid::of(oid))
}

/// `value`, of the type `base` that is no composite, by its type.
fn scalar(value: PgValueRef<'_>, base: &PgTypeInfo) -> Result<Value, BoxDynError> {
    if matches!(base.kind(), PgTypeKind::Enum(_)) {
        return Ok(Value::Text(value.as_str()?.to_owned()));
    }

    Ok(match builtin(base) {
        Some(Oid::Bool) => Value::Bool(dec(value)?),
        Some(Oid::Int2) => Value::I16(dec(value)?),
        Some(Oid::Int4) => Value::I32(dec(value)?),
        Some(Oid::Int8) => Value::I64(dec(value)?),
        Some(Oid::Float4) => Value::F32(dec(value)?),
        Some(Oid::Float8) => Value::F64(dec(value)?),
        Some(oid) if oid.is_text() => Value::Text(value.as_str()?.to_owned()),
        Some(Oid::Bytea) => Value::Bytes(dec::<Vec<u8>>(value)?.into()),
        #[cfg(feature = "uuid")]
        Some(Oid::Uuid) => Value::Uuid(dec(value)?),
        #[cfg(feature = "chrono")]
        Some(Oid::Date) => Value::Date(dec(value)?),
        #[cfg(feature = "chrono")]
        Some(Oid::Time) => Value::Time(dec(value)?),
        #[cfg(feature = "chrono")]
        Some(Oid::Timestamp) => Value::Timestamp(dec(value)?),
        #[cfg(feature = "chrono")]
        Some(Oid::Timestamptz) => Value::TimestampTz(dec(value)?),
        #[cfg(feature = "decimal")]
        Some(Oid::Numeric) => Value::Decimal(dec(value)?),
        Some(Oid::Json) => Value::Json(serde_json::from_slice(value.as_bytes()?)?),
        Some(Oid::Jsonb) => {
            let document = match value.as_bytes()?.split_first() {
                Some((1, document)) => document,
                other => return Err(FieldReadError::JsonbVersion(other.map(|(v, _)| *v)).into()),
            };

            Value::Json(serde_json::from_slice(document)?)
        }
        _ => return Err(FieldReadError::Unsupported(base.clone()).into()),
    })
}

/// Why a field of a composite value could not be read by its type in the
/// database. It reaches a caller as the source of a `RowError::Read`, inside
/// the [`sqlx::Error`] that sqlx's record decoder returned.
#[must_use]
#[non_exhaustive]
#[derive(Debug)]
pub enum FieldReadError {
    /// A field of this type is never read.
    Unsupported(PgTypeInfo),
    /// A binary `jsonb` of another version than 1, or without one.
    JsonbVersion(Option<u8>),
    /// A composite in the text format, whose fields sqlx gives without
    /// their types; rupa reads every row in the binary format.
    TextFormat,
    /// An array of this many dimensions, more than one, which no `Vec`
    /// holds.
    Dimensions(u32),
}

impl fmt::Display for FieldReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FieldReadError::Unsupported(ty) => {
                write!(f, "a field of the type {} is never read", ty.name())
            }
            FieldReadError::JsonbVersion(Some(version)) => {
                write!(f, "a jsonb value of the unknown version {version}")
            }
            FieldReadError::JsonbVersion(None) => f.write_str("a jsonb value without a version"),
            FieldReadError::TextFormat => {
                f.write_str("a composite is only read in the binary format")
            }
            FieldReadError::Dimensions(n) => write!(f, "an array of {n} dimensions"),
        }
    }
}

impl StdError for FieldReadError {}

/// Why a decoded composite value is not one of the Rust type asked for. It
/// reaches a caller as the source of a `RowError::Read`; fields that differ
/// are a `RowError::Fields` instead.
#[must_use]
#[non_exhaustive]
#[derive(Debug)]
pub enum ConvertError {
    /// A value of this type is never read as the type asked for.
    Mismatch(SqlType),
    /// A composite value is never read as the type asked for, which is
    /// none.
    UnexpectedRecord,
    /// An array is never read as the type asked for, which is none.
    UnexpectedArray,
    /// A bit string is never read as the type asked for, which is no set.
    UnexpectedBits,
    /// An integer does not fit the width asked for.
    OutOfRange(i64),
    /// The database's composite type has other fields than the Rust one.
    Fields(FieldMismatch),
    /// A field could not be converted.
    Field {
        /// The field's name.
        name: &'static str,
        /// Why.
        source: Box<ConvertError>,
    },
}

impl ConvertError {
    /// The fields that differ, when that is the cause, however deep.
    fn fields(&self) -> Option<&FieldMismatch> {
        match self {
            ConvertError::Fields(fields) => Some(fields),
            ConvertError::Field { source, .. } => source.fields(),
            _ => None,
        }
    }

    /// The fields that differ, when that is the cause, however deep; this
    /// error otherwise.
    pub(in crate::postgres) fn into_fields(self) -> Result<FieldMismatch, Self> {
        match self {
            ConvertError::Fields(fields) => Ok(fields),
            ConvertError::Field { source, .. } if source.fields().is_some() => source.into_fields(),
            other => Err(other),
        }
    }
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConvertError::Mismatch(found) => write!(f, "a value of {found:?} is never read so"),
            ConvertError::UnexpectedRecord => f.write_str("a composite value is never read so"),
            ConvertError::UnexpectedArray => f.write_str("an array is never read so"),
            ConvertError::UnexpectedBits => f.write_str("a bit string is never read so"),
            ConvertError::OutOfRange(value) => write!(f, "{value} does not fit"),
            ConvertError::Fields(fields) => fields.fmt(f),
            ConvertError::Field { name, .. } => write!(f, "cannot read the field `{name}`"),
        }
    }
}

impl StdError for ConvertError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            ConvertError::Field { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}

/// `decoded` as a value of the composite type `ty`.
pub(in crate::postgres) fn convert(
    ty: &'static CustomType,
    decoded: Decoded,
) -> Result<Value, ConvertError> {
    let (fields, values) = match decoded {
        Decoded::Record { fields, values } => (fields, values),
        Decoded::Value(Value::Null(_)) => return Ok(Value::Null(SqlType::Custom(ty))),
        Decoded::Value(other) => return Err(ConvertError::Mismatch(other.sql_type())),
        Decoded::Array(_) => return Err(ConvertError::UnexpectedArray),
        Decoded::Bits(_) => return Err(ConvertError::UnexpectedBits),
    };

    FieldMismatch::check(ty, fields.iter().map(|(name, _)| name.as_str()))
        .map_err(ConvertError::Fields)?;

    let values = values
        .into_iter()
        .zip(ty.fields())
        .map(|(decoded, declared)| {
            field_value(decoded, declared.sql_type).map_err(|e| ConvertError::Field {
                name: declared.name,
                source: Box::new(e),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Value::Composite(CompositeValue::new(ty, values)))
}

/// A field's or an element's `decoded` value as `want`: an integer narrowed
/// when it fits, a `real` widened, an enum's label found among its type's,
/// an array's elements each as the array's element type.
pub(in crate::postgres) fn field_value(
    decoded: Decoded,
    want: SqlType,
) -> Result<Value, ConvertError> {
    let value = match (decoded, want) {
        (Decoded::Value(value), _) => value,
        (record @ Decoded::Record { .. }, SqlType::Custom(ty)) if ty.is_composite() => {
            return convert(ty, record);
        }
        (Decoded::Record { .. }, _) => return Err(ConvertError::UnexpectedRecord),
        (Decoded::Array(elements), SqlType::Custom(ty)) if ty.is_array() => {
            return array(ty, elements);
        }
        (Decoded::Array(_), _) => return Err(ConvertError::UnexpectedArray),
        (Decoded::Bits(bits), SqlType::Custom(ty)) if ty.is_set() => {
            return Ok(Value::I64(bits.cast_signed()));
        }
        (Decoded::Bits(_), _) => return Err(ConvertError::UnexpectedBits),
    };
    let narrow = |n: i64| Value::narrowed(n, want).ok_or(ConvertError::OutOfRange(n));

    match (value, want) {
        (Value::Null(_), want) => Ok(Value::Null(want)),
        (Value::I16(n), SqlType::I16 | SqlType::I32 | SqlType::I64) => narrow(i64::from(n)),
        (Value::I32(n), SqlType::I16 | SqlType::I32 | SqlType::I64) => narrow(i64::from(n)),
        (Value::I64(n), SqlType::I16 | SqlType::I32 | SqlType::I64) => narrow(n),
        (Value::F32(v), SqlType::F64) => Ok(Value::F64(f64::from(v))),
        (Value::Text(text), SqlType::Custom(ty)) if !ty.is_composite() => Ok(ty.read_text(&text)),
        (value, want) if value.sql_type() == want => Ok(value),
        (value, _) => Err(ConvertError::Mismatch(value.sql_type())),
    }
}

/// `elements` as a value of the array type `ty`, each as its element type.
fn array(ty: &'static CustomType, elements: Vec<Decoded>) -> Result<Value, ConvertError> {
    let element = ty.element().ok_or(ConvertError::UnexpectedArray)?;
    let elements = elements
        .into_iter()
        .map(|decoded| field_value(decoded, element))
        .collect::<Result<_, _>>()?;

    Ok(Value::Array(ArrayValue::new(ty, elements)))
}

/// Reads `value` as sqlx reads a `T`.
fn dec<'r, T: Decode<'r, Postgres>>(value: PgValueRef<'r>) -> Result<T, BoxDynError> {
    T::decode(value)
}
