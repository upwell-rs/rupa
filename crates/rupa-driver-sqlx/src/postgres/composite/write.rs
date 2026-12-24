//! Composite values written in PostgreSQL's binary record format, each
//! field as the database's type.

use std::error::Error as StdError;
use std::fmt;

use rupa_core::custom::{CompositeValue, TypeName};
use rupa_core::{SqlType, Value};
use rupa_sql::wire::{begin_value, end_value};
use sqlx::encode::IsNull;
use sqlx::postgres::{PgArgumentBuffer, PgTypeInfo};
use sqlx::{Encode, Postgres, Type};

use crate::backend::BoxDynError;
use crate::composites::{Composites, Field, FieldKind};
use crate::postgres::oid::Oid;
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
        out.extend_from_slice(&field.oid.to_be_bytes());

        let at = begin_value(&mut **out);
        let written =
            write_field(value, field, composites, out).map_err(|source| WriteError::Field {
                name: declared.name,
                source,
            })?;

        end_value(out, at, matches!(written, IsNull::Yes))?;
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

    match (value, Oid::of(field.base)) {
        (Value::Null(_), _) => Ok(IsNull::Yes),
        (Value::Bool(v), Some(Oid::Bool)) => enc(&v, out),
        (Value::I16(v), _) => int(i64::from(*v), field.base, out),
        (Value::I32(v), _) => int(i64::from(*v), field.base, out),
        (Value::I64(v), _) => int(*v, field.base, out),
        (Value::F32(v), Some(Oid::Float4)) => enc(&v, out),
        (Value::F32(v), Some(Oid::Float8)) => enc(&f64::from(*v), out),
        (Value::F64(v), Some(Oid::Float8)) => enc(&v, out),
        (Value::Text(v), base)
            if base.is_some_and(Oid::is_text) || field.kind == FieldKind::Enum =>
        {
            text(v, out)
        }
        (Value::Enum(v), base)
            if base.is_some_and(Oid::is_text) || field.kind == FieldKind::Enum =>
        {
            text(v.as_str(), out)
        }
        (Value::Bytes(v), Some(Oid::Bytea)) => {
            out.extend_from_slice(v);

            Ok(IsNull::No)
        }
        #[cfg(feature = "uuid")]
        (Value::Uuid(v), Some(Oid::Uuid)) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::Date(v), Some(Oid::Date)) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::Time(v), Some(Oid::Time)) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::Timestamp(v), Some(Oid::Timestamp)) => enc(&v, out),
        #[cfg(feature = "chrono")]
        (Value::TimestampTz(v), Some(Oid::Timestamptz)) => enc(&v, out),
        #[cfg(feature = "decimal")]
        (Value::Decimal(v), Some(Oid::Numeric)) => enc(&v, out),
        (Value::Json(v), Some(Oid::Json)) => {
            serde_json::to_writer(&mut **out, v)?;

            Ok(IsNull::No)
        }
        (Value::Json(v), Some(Oid::Jsonb)) => enc(&sqlx::types::Json(v), out),
        (Value::Composite(v), _) if field.kind == FieldKind::Composite => {
            write(v, field.base, composites, out)
        }
        (Value::Array(v), _) => array::write(v, composites, out),
        (Value::Set(v), Some(Oid::Bit | Oid::Varbit)) => Ok(set::write(v.bits(), out)),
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
    match Oid::of(base) {
        Some(Oid::Int2) => enc(&i16::try_from(v)?, out),
        Some(Oid::Int4) => enc(&i32::try_from(v)?, out),
        Some(Oid::Int8) => enc(&v, out),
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
