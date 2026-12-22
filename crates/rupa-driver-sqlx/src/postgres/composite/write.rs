//! Composite values written in PostgreSQL's binary record format, each
//! field as the database's type.

use std::error::Error as StdError;
use std::fmt;

use rupa_core::custom::{CompositeValue, TypeName};
use rupa_core::{SqlType, Value};
use sqlx::encode::IsNull;
use sqlx::postgres::{PgArgumentBuffer, PgTypeInfo};
use sqlx::{Encode, Postgres, Type};

use super::oid;
use super::oid::is_text;
use crate::backend::BoxDynError;
use crate::composites::{Composites, Field, FieldKind};
use crate::postgres::{array, set};

/// A composite value, bound as its PostgreSQL type.
pub(in crate::postgres) struct Record<'a> {
    pub(in crate::postgres) value: &'a CompositeValue,
    pub(in crate::postgres) composites: &'a Composites,
}

impl Type<Postgres> for Record<'_> {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_name("record")
    }
}

impl Encode<'_, Postgres> for Record<'_> {
    fn encode_by_ref(&self, out: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        let ty = self.value.ty();
        let oid = self
            .composites
            .oid(ty)
            .ok_or(WriteError::Missing(ty.composite_name()))?;

        write(self.value, oid, self.composites, out)
    }

    fn produces(&self) -> Option<PgTypeInfo> {
        Some(PgTypeInfo::with_name(
            self.value.ty().composite_name().quoted(),
        ))
    }
}

/// Writes `value` as a value of the type `oid`, which `composites` has
/// checked against `value`'s type.
fn write(
    value: &CompositeValue,
    oid: u32,
    composites: &Composites,
    out: &mut PgArgumentBuffer,
) -> Result<IsNull, BoxDynError> {
    let ty = value.ty();
    let fields = composites
        .fields(ty, oid)
        .ok_or(WriteError::Missing(ty.composite_name()))?;

    out.extend_from_slice(&i32::try_from(fields.len())?.to_be_bytes());

    for ((field, declared), value) in fields.iter().zip(ty.fields()).zip(value.fields()) {
        let at = out.len() + 4;

        out.extend_from_slice(&field.oid.to_be_bytes());
        out.extend_from_slice(&0_i32.to_be_bytes());

        let len = match write_field(value, field, composites, out) {
            Ok(IsNull::Yes) => -1,
            Ok(IsNull::No) => i32::try_from(out.len() - at - 4)?,
            Err(source) => {
                return Err(WriteError::Field {
                    name: declared.name,
                    source,
                }
                .into());
            }
        };

        out[at..at + 4].copy_from_slice(&len.to_be_bytes());
    }

    Ok(IsNull::No)
}

/// Writes `value` as a value of `field`'s type. An array is written as its
/// own type, which the server checks against the field's.
pub(in crate::postgres) fn write_field(
    value: &Value,
    field: &Field,
    composites: &Composites,
    out: &mut PgArgumentBuffer,
) -> Result<IsNull, BoxDynError> {
    let text = |s: &str, out: &mut PgArgumentBuffer| {
        out.extend_from_slice(s.as_bytes());

        Ok(IsNull::No)
    };

    match (value, field.base) {
        (Value::Null(_), _) => Ok(IsNull::Yes),
        (Value::Bool(v), oid::BOOL) => enc(&v, out),
        (Value::I16(v), base) => int(i64::from(*v), base, out),
        (Value::I32(v), base) => int(i64::from(*v), base, out),
        (Value::I64(v), base) => int(*v, base, out),
        (Value::F32(v), oid::FLOAT4) => enc(&v, out),
        (Value::F32(v), oid::FLOAT8) => enc(&f64::from(*v), out),
        (Value::F64(v), oid::FLOAT8) => enc(&v, out),
        (Value::Text(v), base) if is_text(base) || field.kind == FieldKind::Enum => text(v, out),
        (Value::Enum(v), base) if is_text(base) || field.kind == FieldKind::Enum => {
            text(v.as_str(), out)
        }
        (Value::Bytes(v), oid::BYTEA) => {
            out.extend_from_slice(v);

            Ok(IsNull::No)
        }
        #[cfg(feature = "uuid")]
        (Value::Uuid(v), oid::UUID) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::Date(v), oid::DATE) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::Time(v), oid::TIME) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::Timestamp(v), oid::TIMESTAMP) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::TimestampTz(v), oid::TIMESTAMPTZ) => enc(&v, out),
        #[cfg(feature = "decimal")]
        (Value::Decimal(v), oid::NUMERIC) => enc(&v, out),
        (Value::Json(v), oid::JSON) => {
            serde_json::to_writer(&mut **out, v)?;

            Ok(IsNull::No)
        }
        (Value::Json(v), oid::JSONB) => enc(&sqlx::types::Json(v), out),
        (Value::Composite(v), base) if field.kind == FieldKind::Composite => {
            write(v, base, composites, out)
        }
        (Value::Array(v), _) => array::write(v, composites, out),
        (Value::Set(v), oid::BIT | oid::VARBIT) => Ok(set::write(v.bits(), out)),
        (other, _) => Err(WriteError::Type {
            ty: other.sql_type(),
            oid: field.oid,
        }
        .into()),
    }
}

/// Writes `v` as sqlx writes a PostgreSQL value of its type.
fn enc<'q, T: Encode<'q, Postgres>>(
    v: &T,
    out: &mut PgArgumentBuffer,
) -> Result<IsNull, BoxDynError> {
    v.encode_by_ref(out)
}

/// Writes `v` as the integer type `base`, if it fits.
fn int(v: i64, base: u32, out: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
    match base {
        oid::INT2 => enc(&i16::try_from(v)?, out),
        oid::INT4 => enc(&i32::try_from(v)?, out),
        oid::INT8 => enc(&v, out),
        _ => Err(WriteError::Type {
            ty: SqlType::I64,
            oid: base,
        }
        .into()),
    }
}

/// Why a composite value could not be written. It reaches a caller as the
/// source of the [`sqlx::Error::Encode`] in a `SqlxError::Db`.
#[must_use]
#[non_exhaustive]
#[derive(Debug)]
pub enum WriteError {
    /// The database has no composite type of this name, or none that was
    /// checked against it.
    Missing(TypeName),
    /// A value of `ty` is never written to the type `oid`.
    Type {
        /// The value's type.
        ty: SqlType,
        /// The field's type in the database.
        oid: u32,
    },
    /// A field could not be written.
    Field {
        /// The field's name.
        name: &'static str,
        /// Why.
        source: BoxDynError,
    },
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Missing(ty) => {
                write!(f, "the database has no composite type {}", ty.quoted())
            }
            WriteError::Type { ty, oid } => {
                write!(
                    f,
                    "a {ty:?} value is never written to a field of the type with oid {oid}"
                )
            }
            WriteError::Field { name, .. } => write!(f, "cannot write the field `{name}`"),
        }
    }
}

impl StdError for WriteError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            WriteError::Field { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}
