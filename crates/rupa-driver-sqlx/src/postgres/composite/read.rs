//! Composite values read by their types in the database, then converted to
//! the Rust type's fields.

use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use rupa_core::custom::{CompositeValue, CustomType, FieldMismatch};
use rupa_core::{SqlType, Value};
use sqlx::postgres::types::{Oid, PgRecordDecoder};
use sqlx::postgres::{PgTypeInfo, PgTypeKind, PgValueFormat, PgValueRef};
use sqlx::{Decode, Postgres, Type, TypeInfo as _, ValueRef as _};

use super::oid;
use super::oid::is_text;
use crate::backend::BoxDynError;

/// A value read by its type in the database, before it is converted to the
/// type the Rust field has.
#[derive(Debug)]
pub(in crate::postgres) enum Decoded {
    /// A value of a type other than a composite; an enum's label is text.
    Value(Value),
    /// A composite value: its fields' names and values.
    Record(Vec<(String, Decoded)>),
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

        let info = value.type_info().into_owned();
        let base = base(&info);

        if let PgTypeKind::Composite(fields) = base.kind() {
            let fields = Arc::clone(fields);
            let mut record = PgRecordDecoder::new(value)?;
            let mut decoded = Vec::with_capacity(fields.len());

            for (name, _) in fields.iter() {
                decoded.push((name.clone(), record.try_decode::<Decoded>()?));
            }

            return Ok(Decoded::Record(decoded));
        }

        scalar(value, base).map(Decoded::Value)
    }
}

/// The type `info` stores: a domain's base type, or `info`.
fn base(mut info: &PgTypeInfo) -> &PgTypeInfo {
    while let PgTypeKind::Domain(base) = info.kind() {
        info = base;
    }

    info
}

/// `value`, of the type `base` that is no composite, by its type.
fn scalar(value: PgValueRef<'_>, base: &PgTypeInfo) -> Result<Value, BoxDynError> {
    if matches!(base.kind(), PgTypeKind::Enum(_)) {
        return Ok(Value::Text(value.as_str()?.to_owned()));
    }

    Ok(match base.oid().map_or(0, |Oid(oid)| oid) {
        oid::BOOL => Value::Bool(dec(value)?),
        oid::INT2 => Value::I16(dec(value)?),
        oid::INT4 => Value::I32(dec(value)?),
        oid::INT8 => Value::I64(dec(value)?),
        oid::FLOAT4 => Value::F32(dec(value)?),
        oid::FLOAT8 => Value::F64(dec(value)?),
        oid if is_text(oid) => Value::Text(value.as_str()?.to_owned()),
        oid::BYTEA => Value::Bytes(dec::<Vec<u8>>(value)?.into()),
        #[cfg(feature = "uuid")]
        oid::UUID => Value::Uuid(dec(value)?),
        #[cfg(feature = "chrono")]
        oid::DATE => Value::Date(dec(value)?),
        #[cfg(feature = "chrono")]
        oid::TIME => Value::Time(dec(value)?),
        #[cfg(feature = "chrono")]
        oid::TIMESTAMP => Value::Timestamp(dec(value)?),
        #[cfg(feature = "chrono")]
        oid::TIMESTAMPTZ => Value::TimestampTz(dec(value)?),
        #[cfg(feature = "decimal")]
        oid::NUMERIC => Value::Decimal(dec(value)?),
        oid::JSON => Value::Json(serde_json::from_slice(value.as_bytes()?)?),
        oid::JSONB => {
            let bytes = value.as_bytes()?;
            let bytes = match value.format() {
                PgValueFormat::Binary => {
                    bytes.strip_prefix(&[1]).ok_or("an unknown jsonb version")?
                }
                PgValueFormat::Text => bytes,
            };

            Value::Json(serde_json::from_slice(bytes)?)
        }
        _ => return Err(format!("a field of the type {} is never read", base.name()).into()),
    })
}

/// Why a decoded value is not one of the type asked for.
#[derive(Debug)]
pub(in crate::postgres) enum ConvertError {
    /// A value of `found` is never read as the type asked for.
    Mismatch(String),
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
    pub(in crate::postgres) fn fields(&self) -> Option<&FieldMismatch> {
        match self {
            ConvertError::Fields(fields) => Some(fields),
            ConvertError::Field { source, .. } => source.fields(),
            _ => None,
        }
    }
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConvertError::Mismatch(found) => write!(f, "a value of {found} is never read so"),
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
    let fields = match decoded {
        Decoded::Record(fields) => fields,
        Decoded::Value(Value::Null(_)) => return Ok(Value::Null(SqlType::Custom(ty))),
        Decoded::Value(other) => {
            return Err(ConvertError::Mismatch(format!("{:?}", other.sql_type())));
        }
    };

    FieldMismatch::check(ty, fields.iter().map(|(name, _)| name.as_str()))
        .map_err(ConvertError::Fields)?;

    let values = fields
        .into_iter()
        .zip(ty.fields())
        .map(|((_, decoded), declared)| {
            field_value(decoded, declared.sql_type).map_err(|e| ConvertError::Field {
                name: declared.name,
                source: Box::new(e),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Value::Composite(CompositeValue::new(ty, values)))
}

/// A field's `decoded` value as `want`: an integer narrowed when it fits, a
/// `real` widened, an enum's label found among its type's.
fn field_value(decoded: Decoded, want: SqlType) -> Result<Value, ConvertError> {
    let value = match decoded {
        Decoded::Value(value) => value,
        record @ Decoded::Record(_) => match want {
            SqlType::Custom(ty) if ty.is_composite() => return convert(ty, record),
            _ => return Err(ConvertError::Mismatch("a composite".to_owned())),
        },
    };
    let narrow = |n: i64| match want {
        SqlType::I16 => i16::try_from(n)
            .map(Value::I16)
            .map_err(|_| ConvertError::OutOfRange(n)),
        SqlType::I32 => i32::try_from(n)
            .map(Value::I32)
            .map_err(|_| ConvertError::OutOfRange(n)),
        _ => Ok(Value::I64(n)),
    };

    match (value, want) {
        (Value::Null(_), want) => Ok(Value::Null(want)),
        (Value::I16(n), SqlType::I16 | SqlType::I32 | SqlType::I64) => narrow(i64::from(n)),
        (Value::I32(n), SqlType::I16 | SqlType::I32 | SqlType::I64) => narrow(i64::from(n)),
        (Value::I64(n), SqlType::I16 | SqlType::I32 | SqlType::I64) => narrow(n),
        (Value::F32(v), SqlType::F64) => Ok(Value::F64(f64::from(v))),
        (Value::Text(text), SqlType::Custom(ty)) if !ty.is_composite() => Ok(ty.read_text(&text)),
        (value, want) if value.sql_type() == want => Ok(value),
        (value, _) => Err(ConvertError::Mismatch(format!("{:?}", value.sql_type()))),
    }
}

/// Reads `value` as sqlx reads a `T`.
fn dec<'r, T: Decode<'r, Postgres>>(value: PgValueRef<'r>) -> Result<T, BoxDynError> {
    T::decode(value)
}
